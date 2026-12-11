//! Startup manager: list what runs at login and turn entries off and on.
//!
//! **Disable and enable, with one exception.** [`StartupBackend`] has no delete method. The
//! only way to remove an entry is [`remove`], for one whose program no longer exists,
//! and it can be undone. Disabling is always reversible and, where the OS has
//! a native "disabled" flag (Windows `StartupApproved`, XDG `Hidden=true`), uses it, so
//! the OS's own settings screens show the same state. Machine-wide entries that would
//! need administrator rights are listed but reported as read-only.

#[cfg(any(windows, test))]
mod approved;
#[cfg(any(target_os = "linux", test))]
pub mod autostart;
#[cfg(any(target_os = "macos", test))]
pub mod launchd;
mod remove;
#[cfg(windows)]
mod windows;

pub use remove::{
    can_remove, remove, restore, starts_nothing, RemovableStartup, RemoveError, Saved,
};

use serde::{Deserialize, Serialize};

use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};
use crate::journal::{Change, ChangeKind, Journal, JournalError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Windows `Run` registry key.
    RegistryRun,
    /// Windows Startup folder.
    StartupFolder,
    /// XDG autostart `.desktop` file.
    Autostart,
    /// macOS LaunchAgent.
    LaunchAgent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Runs for this user only; Tidy can change it.
    User,
    /// Runs for everyone; changing it needs administrator rights, so it is read-only.
    Machine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupEntry {
    /// Stable identifier, used with `set_enabled`.
    pub id: String,
    pub name: String,
    /// What it runs (a command line, or the file's name when that is not known).
    pub command: String,
    pub source: Source,
    pub scope: Scope,
    /// Where the entry lives, for display.
    pub location: String,
    pub enabled: bool,
    /// False for entries Tidy may not change (machine-wide ones).
    pub can_toggle: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("no startup entry with id '{0}'")]
    NotFound(String),
    #[error(
        "'{0}' is machine-wide; changing it needs administrator rights, which Tidy never asks for"
    )]
    ReadOnly(String),
    #[error("'{0}' is not a valid entry id")]
    InvalidId(String),
    #[error("startup entries are not supported on this system")]
    Unsupported,
    #[error("'{0}' has changed, so it was left alone")]
    Changed(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Lists and toggles startup entries. There is deliberately no `delete`; see [`remove`].
pub trait StartupBackend {
    fn list(&self) -> Result<Vec<StartupEntry>, StartupError>;
    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), StartupError>;
}

/// The backend for the current OS, or `None` where there is none.
pub fn backend() -> Option<Box<dyn StartupBackend>> {
    #[cfg(target_os = "linux")]
    {
        autostart::AutostartBackend::for_current_user().map(|b| Box::new(b) as _)
    }
    #[cfg(target_os = "macos")]
    {
        launchd::LaunchAgentBackend::for_current_user().map(|b| Box::new(b) as _)
    }
    #[cfg(windows)]
    {
        Some(Box::new(windows::WindowsBackend::new()))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}

/// The backend that can remove dead entries, where there is one.
pub fn remover() -> Option<Box<dyn RemovableStartup>> {
    #[cfg(windows)]
    {
        Some(Box::new(windows::WindowsBackend::new()))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error(transparent)]
    Startup(#[from] StartupError),
    /// The change was made but could not be recorded, or could not be recorded beforehand.
    #[error(transparent)]
    Audit(#[from] AuditError),
    /// The change was made but could not be saved for undo.
    #[error("the change was made, but it could not be saved for undo: {0}")]
    Journal(#[from] JournalError),
}

/// Changes one entry and records it in the audit log. A change that is refused or fails is
/// recorded too. If the log cannot be written an error is returned (a change that was
/// already made stays made, and is reported as such by the caller).
pub fn apply(
    backend: &dyn StartupBackend,
    audit: &AuditLog,
    journal: &Journal,
    id: &str,
    enabled: bool,
) -> Result<(), ApplyError> {
    let action = if enabled {
        AuditAction::Enable
    } else {
        AuditAction::Disable
    };
    let record = |outcome, err: Option<String>| {
        let r = AuditRecord::new(action, std::path::Path::new(id), 0, None, outcome);
        match err {
            Some(e) => r.with_error(e),
            None => r,
        }
    };
    // Look the entry up first so a refusal is clear and nothing unknown is attempted.
    let entries = backend.list()?;
    let Some(entry) = entries.iter().find(|e| e.id == id) else {
        audit.append(&record(AuditOutcome::Refused, Some("not found".into())))?;
        return Err(StartupError::NotFound(id.into()).into());
    };
    if !entry.can_toggle {
        audit.append(&record(AuditOutcome::Refused, Some("read-only".into())))?;
        return Err(StartupError::ReadOnly(id.into()).into());
    }
    if entry.enabled == enabled {
        return Ok(()); // already in the requested state; nothing to do or record
    }
    match backend.set_enabled(id, enabled) {
        Ok(()) => {
            audit.append(&record(AuditOutcome::Done, None))?;
            journal.record(
                &journal.new_id(),
                format!(
                    "{} startup entry '{}'",
                    if enabled { "Enabled" } else { "Disabled" },
                    entry.name
                ),
                ChangeKind::Startup {
                    entry_id: id.to_string(),
                    was_enabled: entry.enabled,
                    now_enabled: enabled,
                },
            )?;
            Ok(())
        }
        Err(e) => {
            audit.append(&record(AuditOutcome::Error, Some(e.to_string())))?;
            Err(e.into())
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UndoError {
    #[error("that change has already been undone")]
    AlreadyUndone,
    #[error("that change is not a startup change")]
    WrongKind,
    /// The entry is no longer in the state Tidy left it in, so it is left as it is now.
    #[error("not undone: {0}")]
    Conflict(String),
    #[error(transparent)]
    Startup(#[from] StartupError),
    #[error(transparent)]
    Audit(#[from] AuditError),
    #[error(transparent)]
    Journal(#[from] JournalError),
}

/// Puts a startup entry back as it was before `change`. Only if the entry is still exactly
/// as Tidy left it: if anything (the user, an installer) has changed it since, nothing is
/// done. Returns the entry id and the state it is (or, for a dry run, would be) set to.
pub fn undo(
    backend: &dyn StartupBackend,
    audit: &AuditLog,
    journal: &Journal,
    change: &Change,
    dry_run: bool,
) -> Result<(String, bool), UndoError> {
    if change.undone_at.is_some() {
        return Err(UndoError::AlreadyUndone);
    }
    let ChangeKind::Startup {
        entry_id,
        was_enabled,
        now_enabled,
    } = &change.kind
    else {
        return Err(UndoError::WrongKind);
    };
    let entries = backend.list()?;
    let Some(entry) = entries.iter().find(|e| &e.id == entry_id) else {
        return Err(UndoError::Conflict(format!(
            "'{entry_id}' no longer exists"
        )));
    };
    if !entry.can_toggle {
        return Err(UndoError::Conflict(format!(
            "'{entry_id}' can no longer be changed by Tidy"
        )));
    }
    if entry.enabled != *now_enabled {
        return Err(UndoError::Conflict(format!(
            "'{entry_id}' has been changed since (it is now {}), so it was left alone",
            if entry.enabled { "enabled" } else { "disabled" }
        )));
    }
    if !dry_run {
        let action = if *was_enabled {
            AuditAction::Enable
        } else {
            AuditAction::Disable
        };
        let rec = AuditRecord::new(
            action,
            std::path::Path::new(entry_id),
            0,
            None,
            AuditOutcome::Done,
        );
        match backend.set_enabled(entry_id, *was_enabled) {
            Ok(()) => audit.append(&rec.with_error("undo"))?,
            Err(e) => {
                audit.append(
                    &AuditRecord::new(
                        action,
                        std::path::Path::new(entry_id),
                        0,
                        None,
                        AuditOutcome::Error,
                    )
                    .with_error(e.to_string()),
                )?;
                return Err(e.into());
            }
        }
        journal.mark_undone(&change.id)?;
    }
    Ok((entry_id.clone(), *was_enabled))
}

#[cfg(test)]
mod tests;
