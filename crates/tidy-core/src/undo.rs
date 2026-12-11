//! Reverses a recorded change, whatever kind it is. Shared by the CLI and the GUI.

use crate::audit::AuditLog;
use crate::journal::{Change, ChangeKind, Journal};

/// What an undo did (or, for a preview, would do), as plain text for the person.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UndoSummary {
    pub dry_run: bool,
    pub lines: Vec<String>,
    /// True if everything is (or would be) back as it was.
    pub complete: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum UndoFailure {
    /// The change is no longer in the state Tidy left it in, was already undone, or cannot
    /// be undone on this system. The message says which.
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
}

pub fn undo_change(
    journal: &Journal,
    audit: &AuditLog,
    change: &Change,
    dry_run: bool,
) -> Result<UndoSummary, UndoFailure> {
    match &change.kind {
        ChangeKind::Startup { .. } => {
            use crate::startup::{self, UndoError};
            let backend = startup::backend().ok_or_else(|| {
                UndoFailure::Refused("startup entries are not supported on this system".into())
            })?;
            match startup::undo(backend.as_ref(), audit, journal, change, dry_run) {
                Ok((entry, to)) => {
                    let state = if to { "enabled" } else { "disabled" };
                    let line = if dry_run {
                        format!("{entry} would be set back to {state}.")
                    } else {
                        format!("{entry} is {state} again.")
                    };
                    Ok(UndoSummary {
                        dry_run,
                        lines: vec![line],
                        complete: true,
                    })
                }
                Err(
                    e @ (UndoError::Conflict(_) | UndoError::AlreadyUndone | UndoError::WrongKind),
                ) => Err(UndoFailure::Refused(e.to_string())),
                Err(e) => Err(UndoFailure::Failed(e.to_string())),
            }
        }
        ChangeKind::StartupRemoved { .. } => {
            use crate::startup::{self, UndoError};
            let backend = startup::remover()
                .ok_or_else(|| UndoFailure::Refused("this can only be undone on Windows".into()))?;
            match startup::restore(backend.as_ref(), audit, journal, change, dry_run) {
                Ok(entry) => {
                    let line = if dry_run {
                        format!("{entry} would be put back.")
                    } else {
                        format!("{entry} is back.")
                    };
                    Ok(UndoSummary {
                        dry_run,
                        lines: vec![line],
                        complete: true,
                    })
                }
                Err(
                    e @ (UndoError::Conflict(_) | UndoError::AlreadyUndone | UndoError::WrongKind),
                ) => Err(UndoFailure::Refused(e.to_string())),
                Err(e) => Err(UndoFailure::Failed(e.to_string())),
            }
        }
        ChangeKind::Registry { .. } => undo_registry(journal, audit, change, dry_run),
    }
}

#[cfg(windows)]
fn undo_registry(
    journal: &Journal,
    audit: &AuditLog,
    change: &Change,
    dry_run: bool,
) -> Result<UndoSummary, UndoFailure> {
    use crate::regclean::{self, RegistryError, RestoreOutcome};
    match regclean::undo(&regclean::WinStore, journal, audit, change, dry_run) {
        Ok(r) => Ok(UndoSummary {
            dry_run,
            complete: r.complete(),
            lines: r
                .items
                .iter()
                .map(|(key, o)| {
                    let what = match o {
                        RestoreOutcome::Restored => "restored".to_string(),
                        RestoreOutcome::WouldRestore => "would be restored".to_string(),
                        RestoreOutcome::AlreadyPresent => {
                            "exists now (changed since), left alone".to_string()
                        }
                        RestoreOutcome::Refused(r) => format!("refused: {r}"),
                        RestoreOutcome::Error(e) => format!("failed: {e}"),
                    };
                    format!("{key}: {what}")
                })
                .collect(),
        }),
        Err(e @ (RegistryError::AlreadyUndone | RegistryError::WrongKind)) => {
            Err(UndoFailure::Refused(e.to_string()))
        }
        Err(e) => Err(UndoFailure::Failed(e.to_string())),
    }
}

#[cfg(not(windows))]
fn undo_registry(
    _: &Journal,
    _: &AuditLog,
    _: &Change,
    _: bool,
) -> Result<UndoSummary, UndoFailure> {
    Err(UndoFailure::Refused(
        "registry changes can only be undone on Windows".into(),
    ))
}
