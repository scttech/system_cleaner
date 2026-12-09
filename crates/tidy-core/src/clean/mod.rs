//! The executor: the only code in Tidy that removes anything.
//!
//! Every planned item goes through the same gauntlet, in order:
//!
//! 1. the target must be a known built-in one that does not need elevation;
//! 2. [`safety::authorize`](crate::safety::authorize) (location, links, protected paths);
//! 3. re-validation against the target's *current* rules (age, filter, excludes, owner,
//!    links, in-use). A plan file is only a list of candidates, never a permission;
//! 4. only then is the [`Disposer`] called, and it accepts nothing but an
//!    [`AuthorizedPath`].
//!
//! Every outcome is written to the audit log, and if the log cannot be written the run
//! stops. Dry run is the default.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};
use crate::inuse::InUseChecker;
use crate::plan::{
    CleanPlan, CleanReport, DeleteMode, ItemReport, Outcome, PlanItem, PLAN_VERSION,
};
use crate::platform;
use crate::safety::{self, Action, AuthorizedPath, Intent, Policy, Refusal};
use crate::scan::{check_item, AgePolicy, CancelToken, Eligibility, Progress, ProgressSink};
use crate::targets::Target;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub struct ExecOptions {
    /// Check everything but change nothing. **On by default**: a real run is opt-in.
    pub dry_run: bool,
    /// Must match the ages used for the scan, or items may no longer qualify.
    pub ages: AgePolicy,
    /// Skip files another program has open. On by default.
    pub detect_in_use: bool,
}

impl Default for ExecOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            ages: AgePolicy::default(),
            detect_in_use: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("this plan has version {found} but this build understands version {PLAN_VERSION}")]
    PlanVersion { found: u32 },
    /// The plan is malformed (for example a group with nothing to keep).
    #[error("the plan is not valid: {0}")]
    InvalidPlan(String),
    /// The audit log could not be written, so the run stopped. `report` covers what was
    /// done up to and including the item that could not be logged.
    #[error("the audit log could not be written, so the run was stopped: {source}")]
    Audit {
        source: AuditError,
        report: Box<CleanReport>,
    },
}

/// Removes an authorized path. Taking [`AuthorizedPath`] (not `Path`) means nothing can be
/// removed without having passed the safety layer.
pub trait Disposer: Sync {
    /// Permanent removal of a file or a whole directory.
    fn delete(&self, path: &AuthorizedPath) -> io::Result<()>;
    /// Move to the Trash / Recycle Bin.
    fn trash(&self, path: &AuthorizedPath) -> io::Result<()>;
}

/// The real thing: the filesystem and the OS Trash.
pub struct OsDisposer;

impl Disposer for OsDisposer {
    fn delete(&self, path: &AuthorizedPath) -> io::Result<()> {
        let p = path.path();
        // Never follows a link: `symlink_metadata`, and `remove_dir_all` removes links
        // inside a tree without entering them.
        if fs::symlink_metadata(p)?.is_dir() {
            fs::remove_dir_all(p)
        } else {
            platform::remove_file(p)
        }
    }

    fn trash(&self, path: &AuthorizedPath) -> io::Result<()> {
        trash::delete(path.path()).map_err(io::Error::other)
    }
}

pub struct Executor<'a> {
    targets: &'a [Target],
    policy: &'a Policy,
    disposer: &'a dyn Disposer,
    audit: &'a AuditLog,
    options: ExecOptions,
}

impl<'a> Executor<'a> {
    pub fn new(
        targets: &'a [Target],
        policy: &'a Policy,
        disposer: &'a dyn Disposer,
        audit: &'a AuditLog,
    ) -> Self {
        Self {
            targets,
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

    /// Runs `plan`. Progress reports items processed (`files_seen`) and space released so
    /// far (`bytes_found`).
    pub fn run(
        &self,
        plan: &CleanPlan,
        sink: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<CleanReport, ExecError> {
        if plan.version != PLAN_VERSION {
            return Err(ExecError::PlanVersion {
                found: plan.version,
            });
        }
        let now = SystemTime::now();
        let in_use = self.options.detect_in_use.then(InUseChecker::new);
        let mut roots: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let mut report = CleanReport {
            dry_run: self.options.dry_run,
            ..Default::default()
        };
        let mut freed_so_far = 0u64;

        for (n, item) in plan.items.iter().enumerate() {
            if cancel.is_cancelled() {
                report.cancelled = true;
                break;
            }
            let done = self.process(item, now, in_use.as_ref(), &mut roots, cancel);
            freed_so_far += done.report.freed;
            sink.on_progress(&Progress {
                target_id: &item.target_id,
                files_seen: (n + 1) as u64,
                bytes_found: freed_so_far,
                current_path: &item.path,
            });

            let audit_result = if self.options.dry_run {
                Ok(()) // nothing happened, so there is nothing to record
            } else {
                self.audit.append(&audit_record(&done.report, done.mode))
            };
            report.items.push(done.report);
            if let Err(source) = audit_result {
                return Err(ExecError::Audit {
                    source,
                    report: Box::new(report),
                });
            }
        }
        Ok(report)
    }

    fn process(
        &self,
        item: &PlanItem,
        now: SystemTime,
        in_use: Option<&InUseChecker>,
        roots: &mut HashMap<String, Vec<PathBuf>>,
        cancel: &CancelToken,
    ) -> Processed {
        let mut done = Processed::new(item);
        let refuse = |done: &mut Processed, reason: String| {
            done.report.outcome = Outcome::RefusedBySafety { reason };
        };

        let Some(target) = self.targets.iter().find(|t| t.id == item.target_id) else {
            refuse(&mut done, format!("unknown target '{}'", item.target_id));
            return done;
        };
        done.mode = Some(target.mode);
        if target.needs_elevation {
            refuse(&mut done, "this target needs administrator rights".into());
            return done;
        }

        // Only roots that pass the safety layer on their own are trusted.
        let usable = roots.entry(target.id.clone()).or_insert_with(|| {
            target
                .roots
                .iter()
                .filter(|r| safety::check_root(r, self.policy).is_ok())
                .cloned()
                .collect()
        });
        let intent = Intent {
            action: match target.mode {
                DeleteMode::PermanentCache => Action::Delete,
                DeleteMode::Trash => Action::Trash,
            },
            roots: usable,
        };
        let authorized = match safety::authorize(&item.path, &intent, self.policy) {
            Ok(a) => a,
            Err(Refusal::NotFound) => {
                done.report.outcome = Outcome::Gone;
                return done;
            }
            Err(r) => {
                refuse(&mut done, r.to_string());
                return done;
            }
        };

        match check_item(now, target, &item.path, &self.options.ages, in_use, cancel) {
            Eligibility::Eligible { bytes } => done.report.bytes = bytes,
            Eligibility::InUse => {
                done.report.outcome = Outcome::SkippedInUse;
                return done;
            }
            Eligibility::No(reason) => {
                done.report.outcome = Outcome::NoLongerEligible { reason };
                return done;
            }
        }

        if self.options.dry_run {
            done.report.outcome = Outcome::WouldClean;
            return done;
        }

        let result = match authorized.action() {
            Action::Delete => self.disposer.delete(&authorized),
            Action::Trash => self.disposer.trash(&authorized),
        };
        match result {
            Ok(()) => {
                done.report.outcome = Outcome::Done;
                done.report.freed = done.report.bytes;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => done.report.outcome = Outcome::Gone,
            Err(e) => {
                // A failed directory removal may have removed part of it; report honestly.
                done.report.freed = done
                    .report
                    .bytes
                    .saturating_sub(remaining_bytes(authorized.path()));
                done.report.outcome = if platform::is_lock_error(&e) {
                    Outcome::SkippedInUse
                } else {
                    Outcome::Error {
                        message: e.to_string(),
                    }
                };
            }
        }
        done
    }
}

struct Processed {
    report: ItemReport,
    mode: Option<DeleteMode>,
}

impl Processed {
    fn new(item: &PlanItem) -> Self {
        Self {
            report: ItemReport {
                target_id: item.target_id.clone(),
                path: item.path.clone(),
                // Planned size until the item has been re-measured.
                bytes: item.bytes,
                freed: 0,
                outcome: Outcome::Gone,
            },
            mode: None,
        }
    }
}

/// The audit record for one item's outcome. Shared with the duplicate resolver.
pub(crate) fn audit_record(r: &ItemReport, mode: Option<DeleteMode>) -> AuditRecord {
    let action = match mode {
        Some(DeleteMode::Trash) => AuditAction::Trash,
        _ => AuditAction::Delete,
    };
    let (outcome, error) = match &r.outcome {
        Outcome::Done => (AuditOutcome::Done, None),
        // Dry runs are not audited, so this arm is never recorded in practice.
        Outcome::WouldClean => (AuditOutcome::Skipped, Some("dry run".to_string())),
        Outcome::SkippedInUse => (AuditOutcome::Skipped, Some("in use".to_string())),
        Outcome::Gone => (AuditOutcome::Skipped, Some("already gone".to_string())),
        Outcome::NoLongerEligible { reason } => (AuditOutcome::Skipped, Some(reason.clone())),
        Outcome::RefusedBySafety { reason } => (AuditOutcome::Refused, Some(reason.clone())),
        Outcome::Error { message } => (AuditOutcome::Error, Some(message.clone())),
    };
    let record = AuditRecord::new(action, &r.path, r.freed.max(r.bytes), mode, outcome);
    match error {
        Some(e) => record.with_error(e),
        None => record,
    }
}

/// Total size of what is left at `path` (0 if it is gone). Used to report partial removals.
fn remaining_bytes(path: &Path) -> u64 {
    let Ok(md) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !md.is_dir() {
        return md.len();
    }
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| remaining_bytes(&e.path()))
        .sum()
}
