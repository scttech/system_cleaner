//! Collecting candidate files for the duplicate finder.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use globset::GlobSet;
use rayon::prelude::*;

use crate::platform;
use crate::safety::{Policy, Refusal};
use crate::scan::CancelToken;

pub(crate) struct Entry {
    pub path: PathBuf,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

pub(crate) struct Walker<'a> {
    pub min_size: u64,
    /// Lowercased directory names that are never entered (below a root).
    pub skip_dirs: HashSet<String>,
    /// Also skip every folder whose name starts with a dot.
    pub skip_dot_dirs: bool,
    /// Skip folders that hold a `.git` folder (a project working copy).
    pub skip_repositories: bool,
    pub ignore: Option<GlobSet>,
    /// Lowercase file name endings such as `.dll` that are ignored.
    pub ignore_endings: Vec<String>,
    pub policy: &'a Policy,
    pub cancel: &'a CancelToken,
    pub skipped: AtomicU64,
}

impl Walker<'_> {
    /// All eligible files beneath `root`. Links are never followed or counted.
    pub(crate) fn collect(&self, root: &Path) -> Vec<Entry> {
        self.walk_dir(root)
    }

    fn skip(&self) {
        self.skipped.fetch_add(1, Ordering::Relaxed);
    }

    fn walk_dir(&self, dir: &Path) -> Vec<Entry> {
        if self.cancel.is_cancelled() {
            return Vec::new();
        }
        let read = match fs::read_dir(dir) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(dir = %dir.display(), error = %e, "cannot read directory");
                self.skip();
                return Vec::new();
            }
        };
        let mut files = Vec::new();
        let mut dirs = Vec::new();
        for entry in read {
            let Ok(entry) = entry else {
                self.skip();
                continue;
            };
            let Ok(md) = entry.metadata() else {
                self.skip();
                continue;
            };
            let path = entry.path();
            if platform::is_link(&md) {
                self.skip();
            } else if md.is_dir() {
                if self.should_enter(&entry.file_name().to_string_lossy(), &path) {
                    dirs.push(path);
                }
            } else if md.is_file() {
                if let Some(e) = self.file(path, &md) {
                    files.push(e);
                }
            } else {
                self.skip(); // sockets, devices, ...
            }
        }
        files.extend(
            dirs.par_iter()
                .flat_map_iter(|d| self.walk_dir(d))
                .collect::<Vec<_>>(),
        );
        files
    }

    fn should_enter(&self, name: &str, path: &Path) -> bool {
        if (self.skip_dot_dirs && name.starts_with('.'))
            || self.skip_dirs.contains(&name.to_lowercase())
        {
            return false;
        }
        if self.skip_repositories && fs::symlink_metadata(path.join(".git")).is_ok() {
            return false;
        }
        // A protected location (system folders, credentials) is never searched.
        if self.policy.check_path(path) == Err(Refusal::Protected) {
            self.skip();
            return false;
        }
        true
    }

    fn file(&self, path: PathBuf, md: &Metadata) -> Option<Entry> {
        if md.len() < self.min_size {
            return None;
        }
        if self.ignore.as_ref().is_some_and(|g| g.is_match(&path)) {
            return None;
        }
        if !self.ignore_endings.is_empty() {
            let name = path.file_name()?.to_string_lossy().to_lowercase();
            if self.ignore_endings.iter().any(|e| name.ends_with(e)) {
                return None;
            }
        }
        Some(Entry {
            size: md.len(),
            modified: md.modified().ok(),
            path,
        })
    }
}
