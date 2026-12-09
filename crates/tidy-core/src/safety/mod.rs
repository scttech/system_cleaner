//! The safety layer: the single choke point for anything that deletes or trashes files.
//!
//! [`authorize`] is the only way to obtain an [`AuthorizedPath`], and the executor
//! (Phase 3) will accept nothing else, so "no deletion without a safety check" is
//! enforced by the type system.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::platform;

mod policy;
pub use policy::Policy;

#[cfg(test)]
mod tests;

/// What the caller intends to do with the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Permanent delete. Only ever valid for pure-cache targets.
    Delete,
    /// Move to the Trash / Recycle Bin.
    Trash,
}

/// A request to act on a path, with the allow-list that applies to it.
#[derive(Debug, Clone, Copy)]
pub struct Intent<'a> {
    pub action: Action,
    /// Allow-listed roots for the target. Only paths strictly beneath one are eligible.
    pub roots: &'a [PathBuf],
}

/// Why a path was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum Refusal {
    #[error("path is not absolute")]
    NotAbsolute,
    #[error("path contains a '..' component")]
    ParentTraversal,
    #[error("path has no parent (drive or filesystem root)")]
    NoParent,
    #[error("path does not exist")]
    NotFound,
    #[error("cannot inspect path: {0}")]
    Io(String),
    #[error("path is a symlink, junction or reparse point")]
    Link,
    #[error("path is outside every allow-listed root")]
    OutsideRoots,
    #[error("path is an allow-listed root itself; only its contents may be cleaned")]
    IsRoot,
    #[error("path is protected")]
    Protected,
    #[error("path contains a protected location")]
    ContainsProtected,
    #[error("path is a mount point")]
    MountPoint,
    #[error("allow-listed root is unusable: {0}")]
    BadRoot(String),
}

/// A path that has passed [`authorize`].
///
/// The fields are private and there is no other constructor, so a value of this type
/// is proof that the safety checks ran. It is deliberately not `Clone`.
///
/// ```compile_fail
/// use tidy_core::safety::{Action, AuthorizedPath};
/// let _ = AuthorizedPath { path: "x".into(), action: Action::Trash };
/// ```
#[derive(Debug)]
pub struct AuthorizedPath {
    path: PathBuf,
    action: Action,
}

impl AuthorizedPath {
    /// The fully resolved (canonical) path. Act on this, not on the caller's input.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn action(&self) -> Action {
        self.action
    }
}

/// Validates `path` against `intent` and `policy`.
///
/// Call this again immediately before acting, not only at scan time: the filesystem
/// may have changed in between.
pub fn authorize(
    path: &Path,
    intent: &Intent<'_>,
    policy: &Policy,
) -> Result<AuthorizedPath, Refusal> {
    match check(path, intent, policy) {
        Ok(resolved) => Ok(AuthorizedPath {
            path: resolved,
            action: intent.action,
        }),
        Err(reason) => {
            tracing::warn!(path = %path.display(), %reason, "safety refused path");
            Err(reason)
        }
    }
}

fn check(path: &Path, intent: &Intent<'_>, policy: &Policy) -> Result<PathBuf, Refusal> {
    if !path.is_absolute() {
        return Err(Refusal::NotAbsolute);
    }
    if has_parent_traversal(path) {
        return Err(Refusal::ParentTraversal);
    }
    if path.parent().is_none() {
        return Err(Refusal::NoParent);
    }

    // Links are refused outright rather than followed: we never act through one.
    let md = fs::symlink_metadata(path).map_err(io_refusal)?;
    if platform::is_link(&md) {
        return Err(Refusal::Link);
    }

    // Resolves every intermediate link, so an escape through a parent is caught below.
    let resolved = fs::canonicalize(path).map_err(io_refusal)?;
    let key = platform::compare_key(&resolved);

    // An unusable root (missing, unreadable, protected, a filesystem root) is ignored:
    // dropping a root can only shrink the allow-list. Only if *no* root is usable do we
    // report why.
    let mut inside = false;
    let mut is_root = false;
    let mut usable = 0;
    let mut first_bad = None;
    for root in intent.roots {
        match root_key(root, policy) {
            Ok(root_key) => {
                usable += 1;
                if key == root_key {
                    is_root = true;
                } else if key.starts_with(&root_key) {
                    inside = true;
                }
            }
            Err(bad) => {
                tracing::debug!(root = %root.display(), reason = %bad, "ignoring unusable root");
                first_bad.get_or_insert(bad);
            }
        }
    }
    if usable == 0 {
        if let Some(bad) = first_bad {
            return Err(bad);
        }
    }
    if !inside {
        return Err(if is_root {
            Refusal::IsRoot
        } else {
            Refusal::OutsideRoots
        });
    }

    policy.check(&key)?;

    if platform::crosses_mount(&resolved) {
        return Err(Refusal::MountPoint);
    }
    Ok(resolved)
}

/// Validates a target root on its own, before anything is walked: it must exist, must not
/// be a filesystem root, and must not itself be protected. Scanners call this first.
pub fn check_root(root: &Path, policy: &Policy) -> Result<(), Refusal> {
    root_key(root, policy).map(|_| ())
}

/// Resolves an allow-listed root and rejects roots that are themselves unsafe.
fn root_key(root: &Path, policy: &Policy) -> Result<PathBuf, Refusal> {
    let canon = fs::canonicalize(root).map_err(|e| Refusal::BadRoot(e.to_string()))?;
    if canon.parent().is_none() {
        return Err(Refusal::BadRoot(
            "a filesystem root cannot be a target".into(),
        ));
    }
    let key = platform::compare_key(&canon);
    // A root that merely *contains* a protected location is fine (e.g. a user exclusion
    // inside a cache folder): that location stays protected per path. A root that is
    // itself protected never is.
    if policy.check(&key) == Err(Refusal::Protected) {
        return Err(Refusal::BadRoot(Refusal::Protected.to_string()));
    }
    Ok(key)
}

/// True if any part of the path is "..". Looks at the text of each component and splits
/// it on both separators: inside a Windows verbatim path (`\\?\...`) a ".." is an
/// ordinary name and a `/` is not a separator, so `Component::ParentDir` alone misses it.
fn has_parent_traversal(path: &Path) -> bool {
    path.components().any(|c| {
        matches!(c, Component::ParentDir)
            || c.as_os_str()
                .to_string_lossy()
                .split(['/', '\\'])
                .any(|part| part == "..")
    })
}

fn io_refusal(e: io::Error) -> Refusal {
    if e.kind() == io::ErrorKind::NotFound {
        Refusal::NotFound
    } else {
        Refusal::Io(e.to_string())
    }
}
