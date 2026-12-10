//! `tidy old`: list large files that have not changed in a long time, and move named ones to
//! the Trash on request.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use tidy_core::audit::AuditLog;
use tidy_core::clean::OsDisposer;
use tidy_core::oldfiles::{self, OldOptions, RemoveOptions};
use tidy_core::safety::Policy;
use tidy_core::scan::{CancelToken, NullSink};

use crate::render::{self, human_bytes};
use crate::{age, dupes_cmd};

pub struct OldArgs {
    pub paths: Vec<PathBuf>,
    pub min_size: String,
    pub older_than: String,
    pub top: usize,
    pub json: bool,
    pub remove: Vec<PathBuf>,
    pub yes: bool,
}

pub fn cmd_old(a: OldArgs) -> Result<ExitCode> {
    let mut options = OldOptions::new(a.paths);
    options.min_size = dupes_cmd::parse_size(&a.min_size)?;
    options.min_age = age::parse_age(&a.older_than)?;
    let policy = Policy::for_selected_roots();
    let cancel = CancelToken::new();
    let result = oldfiles::find(&options, &policy, &NullSink, &cancel)?;

    if a.remove.is_empty() {
        if a.json {
            println!("{}", serde_json::to_string_pretty(&result)?);
            return Ok(ExitCode::SUCCESS);
        }
        println!(
            "{} files, {} in all.",
            result.files.len(),
            human_bytes(result.total_bytes())
        );
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        for f in result.files.iter().take(a.top) {
            println!(
                "  {:>10}  {:>5} days  {}",
                human_bytes(f.bytes),
                (now - f.changed_unix) / 86_400,
                f.path.0.display()
            );
        }
        if result.files.len() > a.top {
            println!("  ... and {} more (use --top)", result.files.len() - a.top);
        }
        return Ok(ExitCode::SUCCESS);
    }

    let chosen = a
        .remove
        .iter()
        .map(|p| {
            let p = std::path::absolute(p)?;
            if !result.files.iter().any(|f| f.path.0 == p) {
                bail!("{} is not one of the files found", p.display());
            }
            Ok(p)
        })
        .collect::<Result<Vec<_>>>()?;
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let report = oldfiles::remove(
        &result,
        &chosen,
        &policy,
        &OsDisposer,
        &audit,
        RemoveOptions {
            dry_run: !a.yes,
            detect_in_use: true,
        },
        &NullSink,
        &cancel,
    )?;
    println!("{}", render::render_clean(&report));
    if !a.yes {
        println!("Re-run with --yes to carry this out.");
    }
    Ok(ExitCode::SUCCESS)
}
