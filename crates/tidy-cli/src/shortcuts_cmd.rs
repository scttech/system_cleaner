//! `tidy shortcuts`: list broken shortcuts, and move them to the Recycle Bin on request.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use tidy_core::audit::AuditLog;
use tidy_core::clean::OsDisposer;
use tidy_core::insights::shortcuts::{self, ShortcutReport};
use tidy_core::plan::Outcome;
use tidy_core::safety::Policy;
use tidy_core::scan::CancelToken;
use tidy_core::shortcut_clean::{self, ShortcutDirs};

fn find() -> Result<ShortcutReport> {
    shortcuts::report().context("broken shortcuts are only checked on Windows")
}

pub fn cmd_list(json: bool) -> Result<ExitCode> {
    let report = find()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "{} of {} shortcuts point to something that no longer exists.",
        report.broken.len(),
        report.checked
    );
    for b in &report.broken {
        let note = if b.removable {
            ""
        } else {
            "  (cannot be removed by Tidy)"
        };
        println!("  {}{note}\n      -> {}", b.shortcut.0.display(), b.target);
    }
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_clean(yes: bool) -> Result<ExitCode> {
    let dirs = ShortcutDirs::system().context("broken shortcuts are only cleaned on Windows")?;
    let chosen: Vec<PathBuf> = find()?
        .broken
        .into_iter()
        .filter(|b| b.removable)
        .map(|b| b.shortcut.0)
        .collect();
    if chosen.is_empty() {
        println!("There are no broken shortcuts to remove.");
        return Ok(ExitCode::SUCCESS);
    }
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let report = shortcut_clean::remove(
        &chosen,
        &dirs,
        &Policy::for_selected_roots(),
        &OsDisposer,
        &audit,
        !yes,
        &CancelToken::new(),
    )?;
    if !yes {
        println!("DRY RUN: nothing was changed.");
    }
    for i in &report.items {
        let what = match &i.outcome {
            Outcome::Done => "moved to the Recycle Bin".to_string(),
            Outcome::WouldClean => "would be moved to the Recycle Bin".to_string(),
            other => format!("left alone ({other:?})"),
        };
        println!("  {}: {what}", i.path.display());
    }
    if !yes {
        println!("\nRe-run with --yes to carry this out.");
    }
    Ok(ExitCode::SUCCESS)
}
