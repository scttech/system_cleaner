//! Turning duplicate groups into a removal plan, and executing it.
//!
//! Nothing here picks files on its own: [`plan_from_selection`] takes the user's explicit
//! choice, and [`plan_from_suggestion`] applies a [`KeepStrategy`] only when called.
//! The executor trusts nothing in the plan: before a copy goes to the Trash it re-checks
//! that a kept copy still exists with identical content, and that the copy about to go is
//! still identical to it. Duplicates are only ever moved to the Trash, never deleted.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::hash::hash_file;
use super::{DupeGroup, DupeResult};
use crate::audit::AuditLog;
use crate::clean::{audit_record, Disposer, ExecError, ExecOptions};
use crate::inuse::{InUse, InUseChecker};
use crate::plan::{CleanReport, DeleteMode, ItemReport, Outcome, PlanPath};
use crate::platform;
use crate::safety::{self, Action, Intent, Policy, Refusal};
use crate::scan::{CancelToken, Progress, ProgressSink};

pub const DUPE_PLAN_VERSION: u32 = 1;
const TARGET_ID: &str = "dupes";

/// Which copy to keep when suggesting a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepStrategy {
    /// The copy with the earliest modification time (likely the original).
    Oldest,
    /// The copy with the latest modification time.
    Newest,
    /// The copy with the shortest path (fewest folders deep).
    ShortestPath,
}

/// Index into `group.files` of the copy to keep. Ties break on path, so it is stable.
pub fn suggest_keep(group: &DupeGroup, strategy: KeepStrategy) -> usize {
    let key = |i: usize| {
        let f = &group.files[i];
        let path_len = f.path.0.as_os_str().len();
        let m = f.modified_unix.unwrap_or(i64::MAX);
        match strategy {
            KeepStrategy::Oldest => (m, 0i64, &f.path.0),
            // Files without a time never win "newest": they sort as oldest.
            KeepStrategy::Newest => (-f.modified_unix.unwrap_or(i64::MIN + 1), 0, &f.path.0),
            KeepStrategy::ShortestPath => (path_len as i64, 0, &f.path.0),
        }
    };
    (0..group.files.len())
        .min_by(|&a, &b| key(a).cmp(&key(b)))
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanGroup {
    pub hash: String,
    pub bytes: u64,
    /// Copies that stay. Never empty.
    pub keep: Vec<PlanPath>,
    /// Copies to move to the Trash. Never empty.
    pub remove: Vec<PlanPath>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DupePlan {
    pub version: u32,
    /// Folders that were searched. Only files beneath them may be removed.
    pub roots: Vec<PlanPath>,
    pub groups: Vec<PlanGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("plan version {found} is not understood (expected {DUPE_PLAN_VERSION})")]
    Version { found: u32 },
    #[error("the plan lists no search folders")]
    NoRoots,
    #[error("a group has no copy to keep")]
    EmptyKeep,
    #[error("a group has nothing to remove")]
    EmptyRemove,
    #[error("{0} is both kept and removed")]
    Overlap(String),
    #[error("{0} appears more than once")]
    DuplicatePath(String),
    #[error("{0} is not part of the search results")]
    UnknownPath(String),
    #[error("the selection would remove every copy of a file ({0})")]
    WouldRemoveAll(String),
}

impl DupePlan {
    /// Structural checks that do not need the filesystem.
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.version != DUPE_PLAN_VERSION {
            return Err(PlanError::Version {
                found: self.version,
            });
        }
        if self.roots.is_empty() {
            return Err(PlanError::NoRoots);
        }
        let mut seen: HashSet<&Path> = HashSet::new();
        for g in &self.groups {
            if g.keep.is_empty() {
                return Err(PlanError::EmptyKeep);
            }
            if g.remove.is_empty() {
                return Err(PlanError::EmptyRemove);
            }
            let keep: HashSet<&Path> = g.keep.iter().map(|p| p.0.as_path()).collect();
            for p in g.remove.iter().map(|p| &p.0) {
                if keep.contains(p.as_path()) {
                    return Err(PlanError::Overlap(p.display().to_string()));
                }
            }
            for p in g.keep.iter().chain(&g.remove).map(|p| &p.0) {
                if !seen.insert(p.as_path()) {
                    return Err(PlanError::DuplicatePath(p.display().to_string()));
                }
            }
        }
        Ok(())
    }

    pub fn remove_count(&self) -> usize {
        self.groups.iter().map(|g| g.remove.len()).sum()
    }

    pub fn remove_bytes(&self) -> u64 {
        self.groups
            .iter()
            .map(|g| g.bytes * g.remove.len() as u64)
            .sum()
    }
}

/// Keeps one copy per group chosen by `strategy`; everything else is to be removed.
pub fn plan_from_suggestion(
    result: &DupeResult,
    roots: &[PathBuf],
    strategy: KeepStrategy,
) -> DupePlan {
    let groups = result
        .groups
        .iter()
        .filter(|g| g.files.len() > 1)
        .map(|g| {
            let k = suggest_keep(g, strategy);
            PlanGroup {
                hash: g.hash.clone(),
                bytes: g.bytes_each,
                keep: vec![g.files[k].path.clone()],
                remove: g
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != k)
                    .map(|(_, f)| f.path.clone())
                    .collect(),
            }
        })
        .collect();
    DupePlan {
        version: DUPE_PLAN_VERSION,
        roots: roots.iter().cloned().map(PlanPath).collect(),
        groups,
    }
}

/// A plan removing exactly the listed files. Every listed path must be in the results, and
/// no group may lose all of its copies. Groups with nothing selected are left out.
pub fn plan_from_selection(
    result: &DupeResult,
    roots: &[PathBuf],
    remove: &[PathBuf],
) -> Result<DupePlan, PlanError> {
    let wanted: HashSet<&Path> = remove.iter().map(PathBuf::as_path).collect();
    let known: HashSet<&Path> = result
        .groups
        .iter()
        .flat_map(|g| g.files.iter().map(|f| f.path.0.as_path()))
        .collect();
    if let Some(p) = wanted.iter().find(|p| !known.contains(*p)) {
        return Err(PlanError::UnknownPath(p.display().to_string()));
    }
    let mut groups = Vec::new();
    for g in &result.groups {
        let (rm, keep): (Vec<_>, Vec<_>) = g
            .files
            .iter()
            .partition(|f| wanted.contains(f.path.0.as_path()));
        if rm.is_empty() {
            continue;
        }
        if keep.is_empty() {
            return Err(PlanError::WouldRemoveAll(g.hash.clone()));
        }
        groups.push(PlanGroup {
            hash: g.hash.clone(),
            bytes: g.bytes_each,
            keep: keep.iter().map(|f| f.path.clone()).collect(),
            remove: rm.iter().map(|f| f.path.clone()).collect(),
        });
    }
    let plan = DupePlan {
        version: DUPE_PLAN_VERSION,
        roots: roots.iter().cloned().map(PlanPath).collect(),
        groups,
    };
    plan.validate()?;
    Ok(plan)
}

/// Executes a [`DupePlan`]. Dry run by default; Trash only.
pub struct DupeExecutor<'a> {
    policy: &'a Policy,
    disposer: &'a dyn Disposer,
    audit: &'a AuditLog,
    options: ExecOptions,
}

impl<'a> DupeExecutor<'a> {
    pub fn new(policy: &'a Policy, disposer: &'a dyn Disposer, audit: &'a AuditLog) -> Self {
        Self {
            policy,
            disposer,
            audit,
            options: ExecOptions::default(),
        }
    }

    #[must_use]
    pub fn with_options(mut self, options: ExecOptions) -> Self {
        self.options = options;
        self
    }

    pub fn run(
        &self,
        plan: &DupePlan,
        sink: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<CleanReport, ExecError> {
        plan.validate()
            .map_err(|e| ExecError::InvalidPlan(e.to_string()))?;
        let roots: Vec<PathBuf> = plan
            .roots
            .iter()
            .map(|p| p.0.clone())
            .filter(|r| safety::check_root(r, self.policy).is_ok())
            .collect();
        let in_use = self.options.detect_in_use.then(InUseChecker::new);
        let mut report = CleanReport {
            dry_run: self.options.dry_run,
            ..Default::default()
        };
        let mut seen = 0u64;
        let mut freed = 0u64;

        for group in &plan.groups {
            let keeps = verified_keeps(group);
            for path in group.remove.iter().map(|p| &p.0) {
                if cancel.is_cancelled() {
                    report.cancelled = true;
                    return Ok(report);
                }
                let item = self.process(group, path, &keeps, &roots, in_use.as_ref());
                freed += item.freed;
                seen += 1;
                sink.on_progress(&Progress {
                    target_id: TARGET_ID,
                    files_seen: seen,
                    bytes_found: freed,
                    current_path: path,
                });
                let audited = if self.options.dry_run {
                    Ok(())
                } else {
                    self.audit
                        .append(&audit_record(&item, Some(DeleteMode::Trash)))
                };
                report.items.push(item);
                if let Err(source) = audited {
                    return Err(ExecError::Audit {
                        source,
                        report: Box::new(report),
                    });
                }
            }
        }
        Ok(report)
    }

    fn process(
        &self,
        group: &PlanGroup,
        path: &Path,
        keeps: &[PathBuf],
        roots: &[PathBuf],
        in_use: Option<&InUseChecker>,
    ) -> ItemReport {
        let mut item = ItemReport {
            target_id: TARGET_ID.into(),
            path: path.to_path_buf(),
            bytes: group.bytes,
            freed: 0,
            outcome: Outcome::Gone,
        };
        let no_longer = |reason: &str| Outcome::NoLongerEligible {
            reason: reason.into(),
        };

        let intent = Intent {
            action: Action::Trash,
            roots,
        };
        let authorized = match safety::authorize(path, &intent, self.policy) {
            Ok(a) => a,
            Err(Refusal::NotFound) => return item,
            Err(r) => {
                item.outcome = Outcome::RefusedBySafety {
                    reason: r.to_string(),
                };
                return item;
            }
        };
        if keeps.is_empty() {
            item.outcome = no_longer("no kept copy could be verified, so nothing was removed");
            return item;
        }
        let Ok(md) = fs::symlink_metadata(authorized.path()) else {
            return item;
        };
        if !md.is_file() || md.len() != group.bytes {
            item.outcome = no_longer("the file changed since the search");
            return item;
        }
        if keeps
            .iter()
            .any(|k| same_file::is_same_file(k, authorized.path()).unwrap_or(true))
        {
            item.outcome = no_longer("it is a hard link to a kept copy; removing it frees nothing");
            return item;
        }
        if in_use.is_some_and(|c| c.check(authorized.path()) == InUse::Yes) {
            item.outcome = Outcome::SkippedInUse;
            return item;
        }
        match hash_file(authorized.path()) {
            Ok(h) if h == group.hash => {}
            Ok(_) => {
                item.outcome = no_longer("the content changed since the search");
                return item;
            }
            Err(e) => {
                item.outcome = Outcome::Error {
                    message: e.to_string(),
                };
                return item;
            }
        }
        if self.options.dry_run {
            item.outcome = Outcome::WouldClean;
            return item;
        }
        match self.disposer.trash(&authorized) {
            Ok(()) => {
                item.outcome = Outcome::Done;
                item.freed = group.bytes;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) if platform::is_lock_error(&e) => item.outcome = Outcome::SkippedInUse,
            Err(e) => {
                item.outcome = Outcome::Error {
                    message: e.to_string(),
                }
            }
        }
        item
    }
}

/// Kept copies that still exist as regular files of the right size with the right content.
fn verified_keeps(group: &PlanGroup) -> Vec<PathBuf> {
    group
        .keep
        .iter()
        .map(|p| &p.0)
        .filter(|p| {
            fs::symlink_metadata(p)
                .map(|m| m.is_file() && m.len() == group.bytes)
                .unwrap_or(false)
                && hash_file(p).is_ok_and(|h| h == group.hash)
        })
        .cloned()
        .collect()
}
