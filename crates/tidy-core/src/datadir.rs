//! Where Tidy keeps its own records: settings, audit log, undo journal, registry backups
//! and crash reports.
//!
//! By default that is `Tidy` in the OS application-data directory. It can be moved, in
//! which case a small pointer file (`location.json`) stays in the default directory.
//!
//! Moving only ever *copies*: the old files stay where they were, and anything already in
//! the destination is renamed aside, so no step can lose records. If a chosen folder is
//! not there (an unplugged drive, say), Tidy does not silently fall back to the default,
//! which would forget excluded folders and split the audit log. [`DataDir::available`]
//! fails instead, and with it every action that has to be logged.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::journal::{Journal, JournalError};
use crate::platform;
use crate::safety::{Policy, Refusal};

/// The subfolder created inside the folder the person picks.
pub const FOLDER_NAME: &str = "Tidy Data";
const POINTER: &str = "location.json";
/// Everything that moves.
const ITEMS: &[&str] = &[
    "settings.json",
    "audit.jsonl",
    "changes",
    "registry-backups",
    "crash.json",
    "crash-previous.json",
    "last-scan.json",
];

#[derive(Debug, thiserror::Error)]
pub enum DataDirError {
    #[error("could not determine the application data directory")]
    NoDataDir,
    #[error("Tidy's data folder {} is not available. Reconnect the drive, or switch back to the default folder.", .0.display())]
    Unavailable(PathBuf),
    #[error("the file that says where Tidy keeps its data is damaged: {}", .0.display())]
    BadPointer(PathBuf),
    #[error("that folder cannot be used: {0}")]
    BadDestination(String),
    #[error("could not move Tidy's data: {0}")]
    Io(#[from] io::Error),
    #[error("could not update the undo journal: {0}")]
    Journal(#[from] JournalError),
}

#[derive(Serialize, Deserialize)]
struct Pointer {
    data_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct DataDir {
    default: PathBuf,
}

impl DataDir {
    /// `default` is the directory used when nothing else was chosen.
    pub fn new(default: impl Into<PathBuf>) -> Self {
        Self {
            default: default.into(),
        }
    }

    /// The one for the current user.
    pub fn system() -> Result<Self, DataDirError> {
        dirs::data_dir()
            .map(|d| Self::new(d.join("Tidy")))
            .ok_or(DataDirError::NoDataDir)
    }

    pub fn default_dir(&self) -> &Path {
        &self.default
    }

    fn pointer(&self) -> PathBuf {
        self.default.join(POINTER)
    }

    /// The folder that should be used, whether or not it is currently there.
    pub fn configured(&self) -> Result<PathBuf, DataDirError> {
        match fs::read_to_string(self.pointer()) {
            Ok(text) => serde_json::from_str::<Pointer>(&text)
                .ok()
                .map(|p| p.data_dir)
                .filter(|d| d.is_absolute())
                .ok_or_else(|| DataDirError::BadPointer(self.pointer())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(self.default.clone()),
            Err(e) => Err(e.into()),
        }
    }

    /// The folder to use, or an error if a chosen one is missing.
    pub fn available(&self) -> Result<PathBuf, DataDirError> {
        let dir = self.configured()?;
        if dir != self.default && !dir.is_dir() {
            return Err(DataDirError::Unavailable(dir));
        }
        Ok(dir)
    }

    /// Moves the records into a [`FOLDER_NAME`] folder inside `chosen` and returns it.
    /// `cleaned` are the folders Tidy cleans: records must not live inside one.
    pub fn move_into(
        &self,
        chosen: &Path,
        policy: &Policy,
        cleaned: &[PathBuf],
    ) -> Result<PathBuf, DataDirError> {
        let bad = |why: &str| DataDirError::BadDestination(why.into());
        if !chosen.is_absolute() || !chosen.is_dir() {
            return Err(bad("choose an existing folder"));
        }
        // Picking the data folder itself means that folder, not another one inside it.
        let to = if chosen.file_name().is_some_and(|n| n == FOLDER_NAME) {
            chosen.to_path_buf()
        } else {
            chosen.join(FOLDER_NAME)
        };
        if policy.check_path(&to) == Err(Refusal::Protected) {
            return Err(bad("it is a protected system location"));
        }
        let key = resolved_key(&to);
        if cleaned.iter().any(|c| key.starts_with(resolved_key(c))) {
            return Err(bad(
                "Tidy cleans that location, so it would remove its own records",
            ));
        }
        self.relocate(&to)?;
        Ok(to)
    }

    /// Moves the records back to the default folder.
    pub fn move_to_default(&self) -> Result<(), DataDirError> {
        self.relocate(&self.default)
    }

    /// Goes back to the default folder *without* copying anything, for when the chosen
    /// folder is gone. Whatever was in the default folder before is used again.
    pub fn use_default(&self) -> Result<(), DataDirError> {
        match fs::rename(self.pointer(), self.default.join("location-previous.json")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    fn relocate(&self, to: &Path) -> Result<(), DataDirError> {
        let from = self.available()?;
        let (from_key, to_key) = (resolved_key(&from), resolved_key(to));
        if from_key == to_key {
            return Ok(());
        }
        let nested = to_key.starts_with(&from_key) || from_key.starts_with(&to_key);
        if nested {
            return Err(DataDirError::BadDestination(
                "it is inside the current data folder, or contains it".into(),
            ));
        }

        fs::create_dir_all(to)?;
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        for name in ITEMS {
            let there = to.join(name);
            if fs::symlink_metadata(&there).is_ok() {
                fs::rename(&there, to.join(format!("{name}.old-{stamp}")))?;
            }
            copy(&from.join(name), &there)?;
        }
        Journal::open(to.join("changes")).rebase_backups(&from, to)?;

        // Last, so that any failure above leaves the old folder in use.
        if to == self.default {
            self.use_default()
        } else {
            fs::create_dir_all(&self.default)?;
            let tmp = self.default.join("location.json.tmp");
            let pointer = Pointer {
                data_dir: to.to_path_buf(),
            };
            fs::write(
                &tmp,
                serde_json::to_string_pretty(&pointer).map_err(io::Error::from)?,
            )?;
            fs::rename(tmp, self.pointer())?;
            Ok(())
        }
    }
}

/// The configured folder for the current user, falling back to the default only if the
/// pointer cannot be read. For *locating* files; anything that acts must go through
/// [`DataDir::available`].
pub fn current() -> Option<PathBuf> {
    let d = DataDir::system().ok()?;
    Some(
        d.configured()
            .unwrap_or_else(|_| d.default_dir().to_path_buf()),
    )
}

/// A comparable form of a path that may not exist yet: its nearest existing ancestor is
/// resolved, so links and letter case do not hide that two paths are related.
fn resolved_key(p: &Path) -> PathBuf {
    for ancestor in p.ancestors() {
        if let Ok(real) = fs::canonicalize(ancestor) {
            let rest = p.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return platform::compare_key(&real.join(rest));
        }
    }
    platform::compare_key(p)
}

/// Copies a file or folder. Missing sources and links are ignored.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let md = match fs::symlink_metadata(from) {
        Ok(md) => md,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if platform::is_link(&md) {
        return Ok(());
    }
    if md.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::ChangeKind;

    struct Fx {
        dir: tempfile::TempDir,
        data: DataDir,
    }

    /// A default data folder with some records in it, and an empty "other drive".
    fn fx() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let default = dir.path().join("appdata/Tidy");
        fs::create_dir_all(default.join("registry-backups")).unwrap();
        fs::write(default.join("settings.json"), "settings").unwrap();
        fs::write(default.join("audit.jsonl"), "audit").unwrap();
        fs::write(default.join("registry-backups/1.json"), "backup").unwrap();
        let journal = Journal::open(default.join("changes"));
        let kind = ChangeKind::Registry {
            backup: default.join("registry-backups/1.json").into(),
            keys: vec!["k".into()],
        };
        journal.record(&journal.new_id(), "removed", kind).unwrap();
        fs::create_dir_all(dir.path().join("other")).unwrap();
        Fx {
            data: DataDir::new(default),
            dir,
        }
    }

    fn move_to_other(f: &Fx) -> PathBuf {
        f.data
            .move_into(&f.dir.path().join("other"), &Policy::empty(), &[])
            .unwrap()
    }

    fn backup_path(dir: &Path) -> PathBuf {
        match &Journal::open(dir.join("changes")).list().unwrap()[0].kind {
            ChangeKind::Registry { backup, .. } => backup.0.clone(),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn the_default_is_used_until_something_else_is_chosen() {
        let f = fx();
        assert_eq!(f.data.available().unwrap(), f.data.default_dir());
    }

    #[test]
    fn moving_copies_everything_and_keeps_the_originals() {
        let f = fx();
        let to = move_to_other(&f);
        assert_eq!(to, f.dir.path().join("other").join(FOLDER_NAME));
        assert_eq!(f.data.available().unwrap(), to);
        for name in ["settings.json", "audit.jsonl", "registry-backups/1.json"] {
            assert!(to.join(name).is_file(), "{name} copied");
            assert!(f.data.default_dir().join(name).is_file(), "{name} kept");
        }
        assert_eq!(backup_path(&to), to.join("registry-backups").join("1.json"));
    }

    #[test]
    fn moving_back_sets_the_stale_copies_aside() {
        let f = fx();
        let to = move_to_other(&f);
        fs::write(to.join("settings.json"), "newer").unwrap();
        f.data.move_to_default().unwrap();
        let default = f.data.default_dir();
        assert_eq!(f.data.available().unwrap(), default);
        assert_eq!(
            fs::read_to_string(default.join("settings.json")).unwrap(),
            "newer"
        );
        let kept_old = fs::read_dir(default).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("settings.json.old-")
        });
        assert!(kept_old);
        assert!(backup_path(default).starts_with(default));
    }

    #[test]
    fn a_missing_folder_is_an_error_not_a_silent_fallback() {
        let f = fx();
        let to = move_to_other(&f);
        fs::rename(&to, f.dir.path().join("unplugged")).unwrap();
        assert!(matches!(
            f.data.available(),
            Err(DataDirError::Unavailable(p)) if p == to
        ));
        assert!(f.data.move_to_default().is_err(), "nothing to copy from");
        f.data.use_default().unwrap();
        assert_eq!(f.data.available().unwrap(), f.data.default_dir());
    }

    #[test]
    fn a_damaged_pointer_is_reported() {
        let f = fx();
        fs::write(f.data.default_dir().join(POINTER), "nonsense").unwrap();
        assert!(matches!(
            f.data.available(),
            Err(DataDirError::BadPointer(_))
        ));
    }

    #[test]
    fn unusable_destinations_are_refused_and_nothing_changes() {
        let f = fx();
        let other = f.dir.path().join("other");
        let refused = |chosen: &Path, policy: &Policy, cleaned: &[PathBuf]| {
            let r = f.data.move_into(chosen, policy, cleaned);
            assert!(
                matches!(r, Err(DataDirError::BadDestination(_))),
                "{}: {r:?}",
                chosen.display()
            );
        };
        refused(Path::new("relative"), &Policy::empty(), &[]);
        refused(&f.dir.path().join("missing"), &Policy::empty(), &[]);
        refused(f.data.default_dir(), &Policy::empty(), &[]);
        refused(&other, &Policy::empty().with_tree(&other), &[]);
        refused(&other, &Policy::empty(), std::slice::from_ref(&other));
        assert_eq!(f.data.available().unwrap(), f.data.default_dir());
        assert!(!other.join(FOLDER_NAME).exists());
    }
}
