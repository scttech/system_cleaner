//! `tidy privacy`: list browser cookies and history, and clear what is asked for.

use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use tidy_core::audit::AuditLog;
use tidy_core::clean::OsDisposer;
use tidy_core::plan::Outcome;
use tidy_core::privacy;
use tidy_core::safety::Policy;
use tidy_core::scan::CancelToken;
use tidy_core::settings::SettingsStore;

use crate::render::human_bytes;

fn find() -> Vec<privacy::Item> {
    privacy::find(&privacy::installed(), &privacy::running())
}

pub fn cmd_list(json: bool) -> Result<ExitCode> {
    let items = find();
    if json {
        println!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(ExitCode::SUCCESS);
    }
    if items.is_empty() {
        println!("No browser cookies or history were found.");
        return Ok(ExitCode::SUCCESS);
    }
    for i in &items {
        let open = if i.running {
            "  (close the browser first)"
        } else {
            ""
        };
        println!("{:<44} {:>10}{open}", i.id, human_bytes(i.bytes));
    }
    println!("\nPreview with `tidy privacy clear <ID>...`. Saved passwords and bookmarks are never touched.");
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_clear(ids: Vec<String>, yes: bool) -> Result<ExitCode> {
    let items = find();
    if let Some(unknown) = ids.iter().find(|id| !items.iter().any(|i| &i.id == *id)) {
        bail!("there is nothing called '{unknown}'; see `tidy privacy list`");
    }
    let mut policy = Policy::for_selected_roots();
    for e in &SettingsStore::open_default()?.load().exclusions {
        policy.add_tree(&e.0);
    }
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let report = privacy::clear(
        &ids,
        &items,
        &policy,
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
            Outcome::Done => "moved to the Trash".to_string(),
            Outcome::WouldClean => "would be moved to the Trash".to_string(),
            Outcome::SkippedInUse => "left alone: close the browser first".to_string(),
            other => format!("left alone ({other:?})"),
        };
        println!("  {}: {what}", i.path.display());
    }
    if !yes {
        println!("\nRe-run with --yes to carry this out.");
    }
    Ok(ExitCode::SUCCESS)
}
