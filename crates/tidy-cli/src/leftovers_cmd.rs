//! `tidy leftovers`: list folders uninstalled programs left behind, and move them to the
//! Recycle Bin on request.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use tidy_core::audit::AuditLog;
use tidy_core::clean::OsDisposer;
use tidy_core::insights::{leftovers, programs};
use tidy_core::leftover_clean;
use tidy_core::plan::Outcome;
use tidy_core::safety::Policy;
use tidy_core::scan::CancelToken;
use tidy_core::settings::SettingsStore;

use crate::render::human_bytes;

pub fn cmd_list(json: bool) -> Result<ExitCode> {
    let found = leftovers::on_this_computer(&programs::installed());
    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(ExitCode::SUCCESS);
    }
    if found.is_empty() {
        println!("No folders left behind by uninstalled programs were found.");
    }
    for l in &found {
        println!("{} ({})\n  {}", l.name, human_bytes(l.bytes), l.folder);
        if let Some(data) = &l.data_folder {
            println!("  settings and data, which Tidy never removes: {data}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_clean(yes: bool) -> Result<ExitCode> {
    let programs_dir =
        leftovers::programs_dir().context("leftover folders are only cleaned on Windows")?;
    let installed = programs::installed();
    let settings = SettingsStore::open_default()?.load();
    let chosen: Vec<PathBuf> = leftovers::on_this_computer(&installed)
        .into_iter()
        .map(|l| PathBuf::from(l.folder))
        .filter(|f| !settings.is_excluded(f))
        .collect();
    if chosen.is_empty() {
        println!("There are no leftover folders to remove.");
        return Ok(ExitCode::SUCCESS);
    }
    let mut policy = Policy::for_selected_roots();
    for e in &settings.exclusions {
        policy.add_tree(&e.0);
    }
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let report = leftover_clean::remove(
        &chosen,
        &programs_dir,
        &installed,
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
