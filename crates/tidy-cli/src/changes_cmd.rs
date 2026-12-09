//! `tidy registry`, `tidy history` and `tidy undo`.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use tidy_core::audit::AuditLog;
use tidy_core::insights::registry as insight;
use tidy_core::journal::{Change, ChangeKind, Journal};
use tidy_core::regclean::{self, Candidate, KeyOutcome, RestoreOutcome};
use tidy_core::scan::CancelToken;

#[cfg(windows)]
fn store() -> Result<Box<dyn regclean::RegistryStore>> {
    Ok(Box::new(regclean::WinStore))
}

#[cfg(not(windows))]
fn store() -> Result<Box<dyn regclean::RegistryStore>> {
    bail!("registry cleanup is only available on Windows")
}

/// Asks the person at the keyboard to type `yes`. Skipped when input is not a terminal
/// (`--yes` was already required to get here).
pub fn confirm(prompt: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Ok(true);
    }
    eprint!("{prompt} Type 'yes' to continue: ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().eq_ignore_ascii_case("yes"))
}

fn live_candidates() -> Result<(insight::RegistryReport, Vec<Candidate>)> {
    let Some(report) = insight::report() else {
        bail!("registry cleanup is only available on Windows");
    };
    let c = regclean::candidates(&report);
    Ok((report, c))
}

pub fn cmd_registry_list(json: bool) -> Result<ExitCode> {
    let (report, cands) = live_candidates()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&cands)?);
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "{} stale registry entries could be cleaned (current user only: Uninstall and App Paths).",
        cands.len()
    );
    for c in &cands {
        println!("  {}  ->  {}", c.name, c.points_to);
    }
    let other = report.dangling.len() - cands.len().min(report.dangling.len());
    if other > 0 {
        println!("{other} more are report-only (machine-wide or startup entries); Tidy never changes those here.");
    }
    println!("They total a few KB and do not slow Windows down; cleaning is optional.");
    println!("Preview with `tidy registry clean`; a backup is always made first and the change can be undone with `tidy undo`.");
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_registry_clean(yes: bool, disclaimer: &str) -> Result<ExitCode> {
    let (_, cands) = live_candidates()?;
    if cands.is_empty() {
        println!("Nothing to clean.");
        return Ok(ExitCode::SUCCESS);
    }
    let store = store()?;
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let journal = Journal::open_default()?;
    let backups = journal
        .dir()
        .parent()
        .map(|p| p.join("registry-backups"))
        .context("could not locate the backup folder")?;
    let env = regclean::Env {
        store: store.as_ref(),
        journal: &journal,
        audit: &audit,
        backups_dir: &backups,
    };

    if !yes {
        let r = regclean::clean(&env, &cands, true, &|_| true, &CancelToken::new())?;
        println!(
            "DRY RUN: nothing was changed. {} of {} entries would be removed:",
            r.would_remove(),
            r.items.len()
        );
        for i in &r.items {
            println!("  {} ({:?})", i.key, i.outcome);
        }
        println!(
            "\nA backup (.json for `tidy undo`, plus a .reg file you can double-click) is written to\n  {}\nbefore anything is removed. Re-run with --yes to carry this out.",
            backups.display()
        );
        return Ok(ExitCode::SUCCESS);
    }

    eprintln!("{disclaimer}");
    eprintln!("Backups: {}", backups.display());
    if !confirm(&format!(
        "This will remove {} registry entries (backed up first).",
        cands.len()
    ))? {
        println!("Cancelled. Nothing was changed.");
        return Ok(ExitCode::SUCCESS);
    }
    // The confirmation may have taken a while: re-read the registry and only act on what is
    // still stale right now.
    let (_, fresh) = live_candidates()?;
    let still: std::collections::HashSet<String> =
        fresh.iter().map(|c| c.key.to_lowercase()).collect();
    let r = regclean::clean(
        &env,
        &cands,
        false,
        &|c| still.contains(&c.key.to_lowercase()),
        &CancelToken::new(),
    )?;
    println!("Removed {} of {} entries.", r.removed(), r.items.len());
    for i in r.items.iter().filter(|i| i.outcome != KeyOutcome::Removed) {
        println!("  {}: {:?}", i.key, i.outcome);
    }
    if let (Some(b), Some(reg), Some(id)) = (&r.backup, &r.backup_reg, &r.change_id) {
        println!("Backup: {}\n        {}", b.display(), reg.display());
        println!("Undo with: tidy undo {id} --yes");
    }
    let failed = r
        .items
        .iter()
        .any(|i| matches!(i.outcome, KeyOutcome::Error(_)));
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

pub fn cmd_history(json: bool) -> Result<ExitCode> {
    let changes = Journal::open_default()?.list()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&changes)?);
        return Ok(ExitCode::SUCCESS);
    }
    if changes.is_empty() {
        println!("No undoable changes recorded.");
    }
    for c in &changes {
        let state = if c.undone_at.is_some() {
            "undone"
        } else {
            "can undo"
        };
        println!("{}  [{state}]  {}  ({})", c.id, c.description, c.ts);
    }
    if !changes.is_empty() {
        println!("\nUndo with `tidy undo <id>` (preview) and `tidy undo <id> --yes`.");
    }
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_undo(id: &str, yes: bool) -> Result<ExitCode> {
    let journal = Journal::open_default()?;
    let change: Change = journal.get(id)?;
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    if yes && !confirm(&format!("Undo: {}.", change.description))? {
        println!("Cancelled. Nothing was changed.");
        return Ok(ExitCode::SUCCESS);
    }
    match &change.kind {
        ChangeKind::Startup { .. } => {
            let Some(backend) = tidy_core::startup::backend() else {
                bail!("startup entries are not supported on this system");
            };
            match tidy_core::startup::undo(backend.as_ref(), &audit, &journal, &change, !yes) {
                Ok((entry, to)) => {
                    let state = if to { "enabled" } else { "disabled" };
                    if yes {
                        println!("{entry} is {state} again.");
                    } else {
                        println!(
                            "DRY RUN: {entry} would be set back to {state}. Re-run with --yes."
                        );
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(
                    e @ (tidy_core::startup::UndoError::Conflict(_)
                    | tidy_core::startup::UndoError::AlreadyUndone),
                ) => {
                    eprintln!("{e}");
                    Ok(ExitCode::FAILURE)
                }
                Err(e) => Err(e.into()),
            }
        }
        ChangeKind::Registry { backup, .. } => {
            let store = store()?;
            match regclean::undo(store.as_ref(), &journal, &audit, &change, !yes) {
                Ok(r) => {
                    for (key, o) in &r.items {
                        let line = match o {
                            RestoreOutcome::Restored => "restored".to_string(),
                            RestoreOutcome::WouldRestore => "would be restored".to_string(),
                            RestoreOutcome::AlreadyPresent => {
                                "exists now (changed since), left alone".to_string()
                            }
                            RestoreOutcome::Refused(r) => format!("refused: {r}"),
                            RestoreOutcome::Error(e) => format!("failed: {e}"),
                        };
                        println!("  {key}: {line}");
                    }
                    if !yes {
                        println!(
                            "DRY RUN: nothing was changed. Re-run with --yes. (Backup: {})",
                            backup.0.display()
                        );
                    } else if !r.complete() {
                        eprintln!("Some entries could not be restored; see above. The backup is kept at {}.", backup.0.display());
                        return Ok(ExitCode::FAILURE);
                    }
                    Ok(ExitCode::SUCCESS)
                }
                Err(e @ regclean::RegistryError::AlreadyUndone) => {
                    eprintln!("{e}");
                    Ok(ExitCode::FAILURE)
                }
                Err(e) => Err(e.into()),
            }
        }
    }
}
