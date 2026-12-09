use std::fs;
use std::path::{Path, PathBuf};

use super::Refusal;
use crate::platform;

/// The set of locations that must never be touched.
///
/// * **tree** entries protect the path and everything beneath it.
/// * **exact** entries protect only that directory itself (e.g. the home directory,
///   whose children are judged separately).
///
/// In both cases a path that would *contain* a protected entry (an ancestor, such as a
/// drive root or the home directory) is refused too, so a whole-directory delete can
/// never sweep a protected location away with it.
#[derive(Debug, Clone, Default)]
pub struct Policy {
    trees: Vec<PathBuf>,
    exact: Vec<PathBuf>,
}

impl Policy {
    /// A policy that protects nothing. Intended for tests.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Protections for a search the user points at folders of their own choosing (duplicate
    /// finding): system directories and credential folders stay protected, but the home
    /// directory and document-style folders do not, because the user may select them as
    /// roots on purpose. Only files are ever candidates there, never directories.
    pub fn for_selected_roots() -> Self {
        let mut p = Self::empty();
        for t in platform::system_protected_trees() {
            p.add_tree(&t);
        }
        for e in platform::system_protected_exact() {
            p.add_exact(&e);
        }
        if let Some(home) = dirs::home_dir() {
            for sub in platform::home_protected_subdirs() {
                p.add_tree(&home.join(sub));
            }
        }
        p
    }

    /// Built-in protections for the current OS and user: system directories, the home
    /// directory, credential folders, and the user's document-style folders. Used for junk
    /// cleanup, where none of those are ever candidates.
    pub fn for_current_os() -> Self {
        let mut p = Self::for_selected_roots();
        if let Some(home) = dirs::home_dir() {
            p.add_exact(&home);
        }
        // Downloads is intentionally absent: it is a "Review" cleanup target.
        for dir in [
            dirs::document_dir(),
            dirs::picture_dir(),
            dirs::desktop_dir(),
            dirs::video_dir(),
            dirs::audio_dir(),
        ]
        .into_iter()
        .flatten()
        {
            p.add_tree(&dir);
        }
        p
    }

    pub fn with_tree(mut self, path: impl AsRef<Path>) -> Self {
        self.add_tree(path.as_ref());
        self
    }

    pub fn with_exact(mut self, path: impl AsRef<Path>) -> Self {
        self.add_exact(path.as_ref());
        self
    }

    /// Protects `path` and everything beneath it (also used for user exclusions).
    pub fn add_tree(&mut self, path: &Path) {
        push_keys(&mut self.trees, path);
    }

    /// Protects only `path` itself.
    pub fn add_exact(&mut self, path: &Path) {
        push_keys(&mut self.exact, path);
    }

    /// Checks a path against the policy by location alone (no allow-list, no link or
    /// existence checks). Resolves the path if it exists, otherwise compares it as written.
    pub fn check_path(&self, path: &Path) -> Result<(), Refusal> {
        let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.check(&platform::compare_key(&resolved))
    }

    /// `key` must already be a `platform::compare_key` of a resolved path.
    pub(super) fn check(&self, key: &Path) -> Result<(), Refusal> {
        if self.trees.iter().any(|t| key.starts_with(t)) || self.exact.iter().any(|e| key == e) {
            return Err(Refusal::Protected);
        }
        // Equal paths were handled above, so any remaining match is a proper ancestor.
        if self
            .trees
            .iter()
            .chain(&self.exact)
            .any(|p| p.starts_with(key))
        {
            return Err(Refusal::ContainsProtected);
        }
        Ok(())
    }
}

/// Records both the lexical and the symlink-resolved form of a protected path, so a
/// protected folder is still recognized when reached through its real location.
fn push_keys(list: &mut Vec<PathBuf>, path: &Path) {
    let lexical = platform::compare_key(path);
    let mut keys = vec![lexical.clone()];
    if let Ok(real) = fs::canonicalize(path) {
        let real = platform::compare_key(&real);
        if real != lexical {
            keys.push(real);
        }
    }
    for k in keys {
        if !list.contains(&k) {
            list.push(k);
        }
    }
}
