//! The parallel directory walk with all-or-nothing rollup.
//!
//! Each directory yields a [`Node`]. A node is `full` when every entry beneath it
//! qualifies, in which case the *parent* may report it as one item. If anything inside
//! does not qualify (too new, wrong name, unreadable, a link, excluded, ...) the node is
//! not full and its qualifying descendants are reported individually instead. This is
//! what guarantees a plan never deletes a file the scanner judged ineligible.

use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use rayon::prelude::*;

use super::{unix_secs, CancelToken, Eligibility, Progress, ProgressSink};
use crate::inuse::{InUse, InUseChecker};
use crate::plan::ScanItem;
use crate::platform::{self, OwnerCheck};
use crate::targets::Target;

/// Emit a progress update every this many files.
const PROGRESS_EVERY: u64 = 256;

struct Node {
    path: PathBuf,
    bytes: u64,
    files: u64,
    newest: Option<SystemTime>,
    full: bool,
    /// Finer-grained items, populated only when `!full`.
    items: Vec<ScanItem>,
}

impl Node {
    fn blocked(path: PathBuf) -> Self {
        Self {
            path,
            bytes: 0,
            files: 0,
            newest: None,
            full: false,
            items: Vec::new(),
        }
    }

    fn combine(path: PathBuf, children: Vec<Node>, incomplete: bool) -> Self {
        let full = !incomplete && children.iter().all(|c| c.full);
        let bytes = children.iter().map(|c| c.bytes).sum();
        let files = children.iter().map(|c| c.files).sum();
        let newest = children.iter().filter_map(|c| c.newest).max();
        let items = if full {
            Vec::new()
        } else {
            children.into_iter().flat_map(Node::into_items).collect()
        };
        Self {
            path,
            bytes,
            files,
            newest,
            full,
            items,
        }
    }

    /// What this node contributes to its parent's report.
    fn into_items(self) -> Vec<ScanItem> {
        if !self.full {
            return self.items;
        }
        if self.files == 0 {
            return Vec::new(); // nothing but empty folders: not worth reporting
        }
        vec![ScanItem {
            path: self.path,
            bytes: self.bytes,
            modified_unix: self.newest.and_then(unix_secs),
        }]
    }
}

pub(super) struct Walker<'a> {
    now: SystemTime,
    target: &'a Target,
    /// Effective minimum age (target default, possibly overridden by the user's settings).
    min_age: Option<Duration>,
    in_use: Option<&'a InUseChecker>,
    exclude_keys: Vec<PathBuf>,
    owner: OwnerCheck,
    sink: &'a dyn ProgressSink,
    cancel: &'a CancelToken,
    files: AtomicU64,
    bytes: AtomicU64,
    skipped: AtomicU64,
    in_use_files: AtomicU64,
    in_use_bytes: AtomicU64,
}

impl<'a> Walker<'a> {
    pub(super) fn new(
        now: SystemTime,
        target: &'a Target,
        min_age: Option<Duration>,
        in_use: Option<&'a InUseChecker>,
        sink: &'a dyn ProgressSink,
        cancel: &'a CancelToken,
    ) -> Self {
        Self {
            now,
            target,
            min_age,
            in_use,
            exclude_keys: target
                .excludes
                .iter()
                .map(|p| platform::compare_key(p))
                .collect(),
            owner: OwnerCheck::detect(),
            sink,
            cancel,
            files: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            skipped: AtomicU64::new(0),
            in_use_files: AtomicU64::new(0),
            in_use_bytes: AtomicU64::new(0),
        }
    }

    pub(super) fn in_use_files(&self) -> u64 {
        self.in_use_files.load(Ordering::Relaxed)
    }

    pub(super) fn in_use_bytes(&self) -> u64 {
        self.in_use_bytes.load(Ordering::Relaxed)
    }

    pub(super) fn skipped(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
    }

    /// Final progress update for the target.
    pub(super) fn report_done(&self, path: &Path) {
        self.report(path);
    }

    /// Applies exactly the rules a scan applies, to one path.
    pub(super) fn check_path(&self, path: &Path) -> Eligibility {
        let md = match fs::symlink_metadata(path) {
            Ok(md) => md,
            Err(e) => return Eligibility::No(format!("cannot inspect it: {e}")),
        };
        if self.is_under_excluded(path) {
            return Eligibility::No("it belongs to another cleanup category".into());
        }
        let node = self.visit(path.to_path_buf(), &md);
        if node.full && node.files > 0 {
            Eligibility::Eligible { bytes: node.bytes }
        } else if self.in_use_files() > 0 {
            Eligibility::InUse
        } else {
            Eligibility::No(
                "it no longer qualifies: too new, not a matching file, changed since the scan, or contains links or unreadable items".into(),
            )
        }
    }

    /// Candidate items beneath `root`. The root itself is never an item.
    pub(super) fn scan_root(&self, root: &Path) -> Vec<ScanItem> {
        let (children, _incomplete) = self.children(root);
        children.into_iter().flat_map(Node::into_items).collect()
    }

    fn skip(&self) {
        self.skipped.fetch_add(1, Ordering::Relaxed);
    }

    fn report(&self, current: &Path) {
        self.sink.on_progress(&Progress {
            target_id: &self.target.id,
            files_seen: self.files.load(Ordering::Relaxed),
            bytes_found: self.bytes.load(Ordering::Relaxed),
            current_path: current,
        });
    }

    /// Visits a directory's entries in parallel. The flag is true if any entry could not
    /// be inspected, which keeps the directory from being reported as a whole.
    fn children(&self, dir: &Path) -> (Vec<Node>, bool) {
        let read = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) => {
                tracing::debug!(dir = %dir.display(), error = %e, "cannot read directory");
                self.skip();
                return (Vec::new(), true);
            }
        };
        let mut entries = Vec::new();
        let mut incomplete = false;
        for entry in read {
            match entry.and_then(|e| e.metadata().map(|md| (e.path(), md))) {
                Ok(pair) => entries.push(pair),
                Err(e) => {
                    tracing::debug!(dir = %dir.display(), error = %e, "cannot inspect entry");
                    self.skip();
                    incomplete = true;
                }
            }
        }
        let nodes = entries
            .into_par_iter()
            .map(|(path, md)| self.visit(path, &md))
            .collect();
        (nodes, incomplete)
    }

    fn visit(&self, path: PathBuf, md: &Metadata) -> Node {
        if self.cancel.is_cancelled() {
            return Node::blocked(path);
        }
        // Links are never followed, and never counted: they cannot be authorized anyway.
        if platform::is_link(md) {
            self.skip();
            return Node::blocked(path);
        }
        if md.is_dir() {
            if self.is_excluded(&path) {
                return Node::blocked(path);
            }
            if self.target.owner_only && !self.owner.is_owner(md) {
                self.skip();
                return Node::blocked(path);
            }
            let (children, incomplete) = self.children(&path);
            // A directory changed recently (an entry was added or removed) is never
            // reported as a whole, even if every file inside is old. Its old children
            // are still reported individually.
            let recently_changed = !self.old_enough(md.modified().ok());
            return Node::combine(path, children, incomplete || recently_changed);
        }
        if md.is_file() {
            return self.file(path, md);
        }
        // Sockets, FIFOs, devices and the like.
        self.skip();
        Node::blocked(path)
    }

    fn is_under_excluded(&self, path: &Path) -> bool {
        let key = platform::compare_key(path);
        self.exclude_keys.iter().any(|x| key.starts_with(x))
    }

    fn is_excluded(&self, path: &Path) -> bool {
        !self.exclude_keys.is_empty() && self.exclude_keys.contains(&platform::compare_key(path))
    }

    fn file(&self, path: PathBuf, md: &Metadata) -> Node {
        let modified = md.modified().ok();
        let mut eligible = self
            .target
            .filter
            .matches(path.file_name().unwrap_or_default())
            && self.old_enough(modified)
            && (!self.target.owner_only || self.owner.is_owner(md));
        if eligible && self.in_use.is_some_and(|c| c.check(&path) == InUse::Yes) {
            eligible = false;
            self.in_use_files.fetch_add(1, Ordering::Relaxed);
            self.in_use_bytes.fetch_add(md.len(), Ordering::Relaxed);
        }

        let seen = self.files.fetch_add(1, Ordering::Relaxed) + 1;
        let bytes = if eligible { md.len() } else { 0 };
        if eligible {
            self.bytes.fetch_add(bytes, Ordering::Relaxed);
        }
        if seen % PROGRESS_EVERY == 0 {
            self.report(&path);
        }
        Node {
            path,
            bytes,
            files: u64::from(eligible),
            newest: modified,
            full: eligible,
            items: Vec::new(),
        }
    }

    /// With a minimum age, an unknown or future timestamp does not qualify. A zero minimum
    /// age means no requirement at all.
    fn old_enough(&self, modified: Option<SystemTime>) -> bool {
        match self.min_age {
            None => true,
            Some(min) if min.is_zero() => true,
            Some(min) => modified
                .and_then(|m| self.now.duration_since(m).ok())
                .is_some_and(|age| age >= min),
        }
    }
}
