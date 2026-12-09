//! Startup manager: list what runs at login and turn entries off and on.
//!
//! **Disable and enable only.** [`StartupBackend`] has no delete method, so nothing in
//! Tidy can remove a startup entry. Disabling is always reversible and, where the OS has
//! a native "disabled" flag (Windows `StartupApproved`, XDG `Hidden=true`), uses it, so
//! the OS's own settings screens show the same state. Machine-wide entries that would
//! need administrator rights are listed but reported as read-only.

#[cfg(any(windows, test))]
mod approved;
#[cfg(any(target_os = "linux", test))]
pub mod autostart;
#[cfg(any(target_os = "macos", test))]
pub mod launchd;
#[cfg(windows)]
mod windows;

use serde::{Deserialize, Serialize};

use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};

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
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

/// Lists and toggles startup entries. There is deliberately no `delete`.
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

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    #[error(transparent)]
    Startup(#[from] StartupError),
    /// The change was made but could not be recorded, or could not be recorded beforehand.
    #[error(transparent)]
    Audit(#[from] AuditError),
}

/// Changes one entry and records it in the audit log. A change that is refused or fails is
/// recorded too. If the log cannot be written an error is returned (a change that was
/// already made stays made, and is reported as such by the caller).
pub fn apply(
    backend: &dyn StartupBackend,
    audit: &AuditLog,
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
            Ok(())
        }
        Err(e) => {
            audit.append(&record(AuditOutcome::Error, Some(e.to_string())))?;
            Err(e.into())
        }
    }
}

#[cfg(test)]
mod tests;
