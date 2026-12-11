//! Removing a startup entry whose program is gone, and putting it back.
//!
//! The one exception to "disable and enable only". An entry may be removed only if it
//! belongs to this user and what it runs definitely no longer exists; both are checked
//! again at the moment of removal. Everything needed to recreate it is saved in the change
//! journal *before* anything is touched.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Scope, Source, StartupBackend, StartupEntry, StartupError, UndoError};
use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};
use crate::clean::Disposer;
use crate::insights::leftovers::runs_nothing;
use crate::journal::{Change, ChangeKind, Journal, JournalError};

/// Exactly what an entry was, so it can be recreated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Saved {
    /// A value in the user's `Run` key.
    RegistryValue {
        name: String,
        /// `REG_EXPAND_SZ` rather than `REG_SZ`.
        expandable: bool,
        data: Vec<u8>,
    },
    /// A shortcut in the user's Startup folder.
    Shortcut { file: String, data: Vec<u8> },
}

/// A backend that can also take an entry out. Only Windows has one.
pub trait RemovableStartup: StartupBackend {
    /// Reads everything needed to recreate the entry.
    fn save(&self, id: &str) -> Result<Saved, StartupError>;
    /// Removes the entry, only if it is still exactly what was saved. A file is moved to
    /// the Trash through `disposer`.
    fn take_out(&self, saved: &Saved, disposer: &dyn Disposer) -> Result<(), StartupError>;
    /// Recreates the entry. Never overwrites one that is there now.
    fn put_back(&self, saved: &Saved) -> Result<(), StartupError>;
}

/// True for a command with nothing in it, or only quotes and spaces (some installers leave
/// `""`). Windows runs nothing for it.
pub fn starts_nothing(command: &str) -> bool {
    command.chars().all(|c| c.is_whitespace() || c == '"')
}

/// Whether Tidy may offer to remove this entry.
pub fn can_remove(e: &StartupEntry) -> bool {
    e.scope == Scope::User
        && matches!(e.source, Source::RegistryRun | Source::StartupFolder)
        && (starts_nothing(&e.command) || runs_nothing(&e.command))
}

#[derive(Debug, thiserror::Error)]
pub enum RemoveError {
    #[error("'{0}' was not removed: only your own entries whose program is gone can be")]
    NotRemovable(String),
    #[error(transparent)]
    Startup(#[from] StartupError),
    #[error(transparent)]
    Audit(#[from] AuditError),
    /// Nothing was removed, because it could not have been undone.
    #[error("nothing was removed, because a backup could not be saved: {0}")]
    Backup(#[from] JournalError),
}

fn record(action: AuditAction, id: &str, outcome: AuditOutcome) -> AuditRecord {
    AuditRecord::new(action, Path::new(id), 0, None, outcome)
}

/// Removes the entry called `id`, after backing it up.
pub fn remove(
    backend: &dyn RemovableStartup,
    disposer: &dyn Disposer,
    audit: &AuditLog,
    journal: &Journal,
    id: &str,
) -> Result<Change, RemoveError> {
    let log = |outcome| record(AuditAction::StartupRemove, id, outcome);
    let entries = backend.list()?;
    let Some(entry) = entries.iter().find(|e| e.id == id) else {
        audit.append(&log(AuditOutcome::Refused).with_error("not found"))?;
        return Err(StartupError::NotFound(id.into()).into());
    };
    if !can_remove(entry) {
        audit.append(&log(AuditOutcome::Refused).with_error("not removable"))?;
        return Err(RemoveError::NotRemovable(entry.name.clone()));
    }
    let saved = backend.save(id)?;
    let change = journal.record(
        &journal.new_id(),
        format!("Removed startup entry '{}'", entry.name),
        ChangeKind::StartupRemoved {
            entry_id: id.to_string(),
            saved: saved.clone(),
        },
    )?;
    if let Err(e) = backend.take_out(&saved, disposer) {
        // Nothing was removed, so there is nothing to undo.
        journal.mark_undone(&change.id)?;
        audit.append(&log(AuditOutcome::Error).with_error(e.to_string()))?;
        return Err(e.into());
    }
    audit.append(&log(AuditOutcome::Done))?;
    Ok(change)
}

/// Recreates a removed entry, unless something by that name exists again. Returns the
/// entry id.
pub fn restore(
    backend: &dyn RemovableStartup,
    audit: &AuditLog,
    journal: &Journal,
    change: &Change,
    dry_run: bool,
) -> Result<String, UndoError> {
    if change.undone_at.is_some() {
        return Err(UndoError::AlreadyUndone);
    }
    let ChangeKind::StartupRemoved { entry_id, saved } = &change.kind else {
        return Err(UndoError::WrongKind);
    };
    if backend.list()?.iter().any(|e| &e.id == entry_id) {
        return Err(UndoError::Conflict(format!(
            "'{entry_id}' exists again, so it was left alone"
        )));
    }
    if !dry_run {
        let log = |outcome| record(AuditAction::StartupRestore, entry_id, outcome);
        if let Err(e) = backend.put_back(saved) {
            audit.append(&log(AuditOutcome::Error).with_error(e.to_string()))?;
            return Err(e.into());
        }
        audit.append(&log(AuditOutcome::Done))?;
        journal.mark_undone(&change.id)?;
    }
    Ok(entry_id.clone())
}

#[cfg(all(test, windows))]
mod tests {
    use std::fs;
    use std::io;
    use std::path::PathBuf;

    use super::*;
    use crate::insights::shortcuts::tests::lnk;
    use crate::safety::AuthorizedPath;
    use crate::startup::windows::WindowsBackend;

    struct FakeTrash;

    impl Disposer for FakeTrash {
        fn delete(&self, _: &AuthorizedPath) -> io::Result<()> {
            panic!("startup entries are never permanently deleted");
        }
        fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
            fs::remove_file(p.path())
        }
    }

    struct Fx {
        dir: tempfile::TempDir,
        startup: PathBuf,
        backend: WindowsBackend,
        audit: AuditLog,
        journal: Journal,
    }

    /// A Startup folder in a temp dir, and registry paths that do not exist. Nothing here
    /// writes to the registry.
    fn fx() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let startup = dir.path().join("Startup");
        fs::create_dir_all(&startup).unwrap();
        Fx {
            backend: WindowsBackend::scratch(r"Software\TidyScratchUnused", startup.clone()),
            audit: AuditLog::open(dir.path().join("audit.jsonl")).unwrap(),
            journal: Journal::open(dir.path().join("changes")),
            startup,
            dir,
        }
    }

    fn shortcut(f: &Fx, file: &str, target: &str) -> PathBuf {
        let p = f.startup.join(file);
        let target = f.dir.path().join(target).to_string_lossy().into_owned();
        fs::write(&p, lnk(&target, "", true, false)).unwrap();
        p
    }

    fn take(f: &Fx, id: &str) -> Result<Change, RemoveError> {
        remove(&f.backend, &FakeTrash, &f.audit, &f.journal, id)
    }

    fn put(f: &Fx, c: &Change, dry_run: bool) -> Result<String, UndoError> {
        restore(&f.backend, &f.audit, &f.journal, c, dry_run)
    }

    #[test]
    fn a_dead_entry_is_removed_and_can_be_put_back_exactly() {
        let f = fx();
        let p = shortcut(&f, "Gone.lnk", "gone.exe");
        let before = fs::read(&p).unwrap();

        let change = take(&f, "startup:user:Gone.lnk").unwrap();
        assert!(!p.exists());
        let change = f.journal.get(&change.id).unwrap();

        put(&f, &change, true).unwrap();
        assert!(!p.exists(), "a preview changes nothing");
        put(&f, &change, false).unwrap();
        assert_eq!(fs::read(&p).unwrap(), before);
        let done = f.journal.get(&change.id).unwrap();
        assert!(matches!(
            put(&f, &done, false),
            Err(UndoError::AlreadyUndone)
        ));
        let actions: Vec<_> = f
            .audit
            .read_all()
            .unwrap()
            .iter()
            .map(|r| r.action)
            .collect();
        assert_eq!(
            actions,
            [AuditAction::StartupRemove, AuditAction::StartupRestore]
        );
    }

    #[test]
    fn an_entry_whose_program_exists_is_never_removed() {
        let f = fx();
        fs::write(f.dir.path().join("here.exe"), b"x").unwrap();
        let p = shortcut(&f, "Here.lnk", "here.exe");
        assert!(matches!(
            take(&f, "startup:user:Here.lnk"),
            Err(RemoveError::NotRemovable(_))
        ));
        assert!(p.exists());
        assert!(f.journal.list().unwrap().is_empty());
    }

    #[test]
    fn unknown_ids_remove_nothing() {
        let f = fx();
        shortcut(&f, "Gone.lnk", "gone.exe");
        for id in [
            "startup:user:Nope.lnk",
            "startup:common:Gone.lnk",
            r"startup:user:..\Gone.lnk",
            "run:hklm:x",
        ] {
            assert!(take(&f, id).is_err(), "{id}");
        }
        assert!(f.startup.join("Gone.lnk").exists());
    }

    #[test]
    fn restoring_never_overwrites_a_newer_entry() {
        let f = fx();
        let p = shortcut(&f, "Gone.lnk", "gone.exe");
        let change = take(&f, "startup:user:Gone.lnk").unwrap();
        fs::write(&p, b"reinstalled").unwrap();
        assert!(matches!(
            put(&f, &change, false),
            Err(UndoError::Conflict(_))
        ));
        assert_eq!(fs::read(&p).unwrap(), b"reinstalled");
    }

    #[test]
    fn nothing_is_removed_if_the_backup_cannot_be_saved() {
        let mut f = fx();
        let p = shortcut(&f, "Gone.lnk", "gone.exe");
        // A file where the journal folder should be.
        let blocked = f.dir.path().join("blocked");
        fs::write(&blocked, b"").unwrap();
        f.journal = Journal::open(blocked);
        assert!(matches!(
            take(&f, "startup:user:Gone.lnk"),
            Err(RemoveError::Backup(_))
        ));
        assert!(p.exists());
    }

    #[test]
    #[ignore = "writes (and cleans up) a scratch key under HKCU"]
    fn registry_value_round_trip_under_a_scratch_key() {
        use winreg::enums::{HKEY_CURRENT_USER, REG_EXPAND_SZ};
        use winreg::RegKey;

        let f = fx();
        let base = format!(r"Software\TidyScratchRemove{}", std::process::id());
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (run, _) = hkcu.create_subkey(format!(r"{base}\Run")).unwrap();
        let gone = f.dir.path().join("gone.exe").display().to_string();
        run.set_value("Gone", &gone).unwrap();
        let mut raw = run.get_raw_value("Gone").unwrap();
        raw.vtype = REG_EXPAND_SZ;
        run.set_raw_value("Gone", &raw).unwrap();
        let backend = WindowsBackend::scratch(&base, f.startup.clone());

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let change =
                remove(&backend, &FakeTrash, &f.audit, &f.journal, "run:hkcu:Gone").unwrap();
            assert!(run.get_raw_value("Gone").is_err());
            restore(&backend, &f.audit, &f.journal, &change, false).unwrap();
            let back = run.get_raw_value("Gone").unwrap();
            assert_eq!(back.bytes, raw.bytes);
            assert_eq!(back.vtype, REG_EXPAND_SZ);
        }));
        hkcu.delete_subkey_all(&base).unwrap();
        result.unwrap();
    }
}

#[cfg(test)]
mod blank_tests {
    use super::starts_nothing;

    #[test]
    fn only_quotes_and_spaces_start_nothing() {
        for blank in ["", "  ", "\"\"", " \"\" "] {
            assert!(starts_nothing(blank), "{blank:?}");
        }
        for real in ["a.exe", "\"C:\\a b\\a.exe\"", "\"\" x"] {
            assert!(!starts_nothing(real), "{real:?}");
        }
    }
}
