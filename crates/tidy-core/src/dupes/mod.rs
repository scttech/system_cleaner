//! Duplicate file finder (Phase 4).
//!
//! Pipeline: walk, group by size, collapse hard links, hash the two ends of each
//! candidate, then hash whole files. Only files whose full BLAKE3 hash matches are
//! reported, so a "duplicate" is always byte-identical.
//!
//! Finding is read-only. Removal lives in [`resolve`]: the core never chooses what to
//! delete on its own; a person (or an explicit [`KeepStrategy`]) does, and the executor
//! re-verifies every file's content before it moves anything to the Trash.

mod hash;
pub mod resolve;
pub(crate) mod walk;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use globset::{Glob, GlobSetBuilder};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::plan::PlanPath;
use crate::safety::{self, Policy};
use crate::scan::{CancelToken, Progress, ProgressSink};

pub use hash::hash_file;
pub use resolve::{
    plan_from_selection, plan_from_suggestion, suggest_keep, DupeExecutor, DupePlan, KeepStrategy,
    PlanError, PlanGroup, DUPE_PLAN_VERSION,
};

/// Directory names never searched below a root (compared case-insensitively). They hold
/// caches, build output, version control data and system or application state, where a
/// "duplicate" is almost never something to remove.
pub const DEFAULT_SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "$recycle.bin",
    "system volume information",
    "appdata",
    "library",
    ".cache",
    ".local",
    ".config",
    ".npm",
    ".cargo",
    ".gradle",
    ".m2",
    ".trash",
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    ".venv",
    "venv",
];

#[derive(Debug, Clone)]
pub struct DupeOptions {
    pub roots: Vec<PathBuf>,
    /// Files smaller than this are ignored. Never below 1 byte (empty files are all equal).
    pub min_size: u64,
    /// Glob patterns matched against the full path of a file; matches are ignored.
    pub ignore: Vec<String>,
    /// Directory names to skip below a root (case-insensitive).
    pub skip_dir_names: Vec<String>,
    /// Skip folders below a root whose name starts with a dot. Tools keep their own state
    /// there (`.expo`, `.rustup`, `.vscode`, ...), often with deliberate copies.
    pub skip_dot_dirs: bool,
    /// Skip any folder below a root that holds a `.git` folder. Projects keep build output
    /// and vendored libraries there (`target`, `node_modules`, ...), with copies on purpose.
    pub skip_repositories: bool,
    /// File extensions to ignore, lowercase and without the leading dot.
    pub ignore_extensions: Vec<String>,
}

impl DupeOptions {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self {
            roots,
            min_size: 1024 * 1024,
            ignore: Vec::new(),
            skip_dir_names: DEFAULT_SKIP_DIRS.iter().map(|s| s.to_string()).collect(),
            skip_dot_dirs: true,
            skip_repositories: true,
            ignore_extensions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DupeFile {
    pub path: PlanPath,
    /// Modification time, seconds since the Unix epoch, if the OS reports one.
    pub modified_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DupeGroup {
    /// Lowercase hex BLAKE3 of the content.
    pub hash: String,
    pub bytes_each: u64,
    /// Two or more files, sorted by path.
    pub files: Vec<DupeFile>,
}

impl DupeGroup {
    /// Space freed if all but one copy were removed.
    pub fn reclaimable_bytes(&self) -> u64 {
        self.bytes_each * (self.files.len() as u64).saturating_sub(1)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DupeResult {
    /// Largest reclaimable space first.
    pub groups: Vec<DupeGroup>,
    pub files_examined: u64,
    /// Entries that could not be read, links, special files and protected folders.
    pub skipped_entries: u64,
    /// Files that are hard links to another file already seen (they share storage).
    pub hardlinks_skipped: u64,
}

impl DupeResult {
    pub fn reclaimable_bytes(&self) -> u64 {
        self.groups.iter().map(DupeGroup::reclaimable_bytes).sum()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DupeError {
    #[error("the search was cancelled")]
    Cancelled,
    #[error("no folders to search")]
    NoRoots,
    #[error("cannot search {}: {reason}", path.display())]
    BadRoot { path: PathBuf, reason: String },
}

fn report(sink: &dyn ProgressSink, phase: &str, seen: u64, bytes: u64, path: &Path) {
    sink.on_progress(&Progress {
        target_id: phase,
        files_seen: seen,
        bytes_found: bytes,
        current_path: path,
    });
}

/// Checks the folders a person chose, and drops any that are inside another.
pub(crate) fn prepare_roots(
    chosen: &[PathBuf],
    policy: &Policy,
) -> Result<Vec<PathBuf>, DupeError> {
    if chosen.is_empty() {
        return Err(DupeError::NoRoots);
    }
    // Roots keep the form the caller gave (made absolute) so reported paths read naturally;
    // the canonical form is only used to drop roots nested inside another root.
    let mut pairs: Vec<(PathBuf, PathBuf)> = Vec::new();
    for r in chosen {
        let bad = |reason: String| DupeError::BadRoot {
            path: r.clone(),
            reason,
        };
        safety::check_root(r, policy).map_err(|e| bad(e.to_string()))?;
        let canon = std::fs::canonicalize(r).map_err(|e| bad(e.to_string()))?;
        let abs = std::path::absolute(r).map_err(|e| bad(e.to_string()))?;
        pairs.push((abs, canon));
    }
    pairs.sort_by(|a, b| a.1.cmp(&b.1));
    pairs.dedup_by(|a, b| a.1 == b.1);
    let canons: Vec<PathBuf> = pairs.iter().map(|p| p.1.clone()).collect();
    let roots: Vec<PathBuf> = pairs
        .into_iter()
        .filter(|(_, c)| !canons.iter().any(|o| o != c && c.starts_with(o)))
        .map(|(a, _)| a)
        .collect();
    Ok(roots)
}

/// Searches `options.roots` for byte-identical files. Read-only. Use
/// [`Policy::for_selected_roots`] unless you have a reason not to.
pub fn find(
    options: &DupeOptions,
    policy: &Policy,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<DupeResult, DupeError> {
    let roots = prepare_roots(&options.roots, policy)?;

    let mut globs = GlobSetBuilder::new();
    for g in &options.ignore {
        let glob = Glob::new(g).map_err(|e| DupeError::BadRoot {
            path: PathBuf::from(g),
            reason: format!("invalid ignore pattern: {e}"),
        })?;
        globs.add(glob);
    }
    let ignore = globs.build().ok().filter(|g| !g.is_empty());

    let walker = walk::Walker {
        min_size: options.min_size.max(1),
        skip_dot_dirs: options.skip_dot_dirs,
        skip_repositories: options.skip_repositories,
        skip_dirs: options
            .skip_dir_names
            .iter()
            .map(|s| s.to_lowercase())
            .collect(),
        ignore,
        ignore_endings: options
            .ignore_extensions
            .iter()
            .map(|e| format!(".{}", e.to_lowercase()))
            .collect(),
        policy,
        cancel,
        skipped: AtomicU64::new(0),
    };

    // Phase 1: walk and group by size.
    let mut entries = Vec::new();
    for root in &roots {
        entries.extend(walker.collect(root));
        report(sink, "dupes:size", entries.len() as u64, 0, root);
    }
    if cancel.is_cancelled() {
        return Err(DupeError::Cancelled);
    }
    let mut result = DupeResult {
        files_examined: entries.len() as u64,
        skipped_entries: walker.skipped.load(Ordering::Relaxed),
        ..Default::default()
    };

    let mut by_size: BTreeMap<u64, Vec<walk::Entry>> = BTreeMap::new();
    for e in entries {
        by_size.entry(e.size).or_default().push(e);
    }
    by_size.retain(|_, v| v.len() > 1);

    // Phase 2: collapse hard links (same file reachable under several names).
    let mut candidates: Vec<walk::Entry> = Vec::new();
    for (_, group) in by_size {
        let mut seen: HashSet<same_file::Handle> = HashSet::new();
        let mut kept = Vec::new();
        for e in group {
            match same_file::Handle::from_path(&e.path) {
                Ok(h) => {
                    if seen.insert(h) {
                        kept.push(e);
                    } else {
                        result.hardlinks_skipped += 1;
                    }
                }
                Err(_) => result.skipped_entries += 1,
            }
        }
        if kept.len() > 1 {
            candidates.extend(kept);
        }
    }

    // Phase 3: partial hash.
    let done = AtomicU64::new(0);
    let hashed: Vec<(walk::Entry, Option<blake3::Hash>)> = candidates
        .into_par_iter()
        .map(|e| {
            if cancel.is_cancelled() {
                return (e, None);
            }
            let h = hash::partial_hash(&e.path, e.size).ok();
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            report(sink, "dupes:partial", n, e.size, &e.path);
            (e, h)
        })
        .collect();
    if cancel.is_cancelled() {
        return Err(DupeError::Cancelled);
    }
    let mut by_partial: HashMap<(u64, [u8; 32]), Vec<walk::Entry>> = HashMap::new();
    for (e, h) in hashed {
        match h {
            Some(h) => by_partial
                .entry((e.size, *h.as_bytes()))
                .or_default()
                .push(e),
            None => result.skipped_entries += 1,
        }
    }
    let candidates: Vec<walk::Entry> = by_partial
        .into_values()
        .filter(|v| v.len() > 1)
        .flatten()
        .collect();

    // Phase 4: full hash.
    let done = AtomicU64::new(0);
    let bytes_done = AtomicU64::new(0);
    let full: Vec<(walk::Entry, Option<blake3::Hash>)> = candidates
        .into_par_iter()
        .map(|e| {
            if cancel.is_cancelled() {
                return (e, None);
            }
            let h = hash::full_hash(&e.path).ok();
            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
            let b = bytes_done.fetch_add(e.size, Ordering::Relaxed) + e.size;
            report(sink, "dupes:full", n, b, &e.path);
            (e, h)
        })
        .collect();
    if cancel.is_cancelled() {
        return Err(DupeError::Cancelled);
    }
    let mut by_full: HashMap<[u8; 32], Vec<walk::Entry>> = HashMap::new();
    for (e, h) in full {
        match h {
            Some(h) => by_full.entry(*h.as_bytes()).or_default().push(e),
            None => result.skipped_entries += 1,
        }
    }

    let mut groups: Vec<DupeGroup> = by_full
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .map(|(h, mut v)| {
            v.sort_by(|a, b| a.path.cmp(&b.path));
            DupeGroup {
                hash: blake3::Hash::from_bytes(h).to_hex().to_string(),
                bytes_each: v[0].size,
                files: v
                    .into_iter()
                    .map(|e| DupeFile {
                        modified_unix: e.modified.and_then(|m| {
                            m.duration_since(UNIX_EPOCH)
                                .ok()
                                .and_then(|d| i64::try_from(d.as_secs()).ok())
                        }),
                        path: PlanPath(e.path),
                    })
                    .collect(),
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        b.reclaimable_bytes()
            .cmp(&a.reclaimable_bytes())
            .then_with(|| a.hash.cmp(&b.hash))
    });
    result.groups = groups;
    Ok(result)
}
