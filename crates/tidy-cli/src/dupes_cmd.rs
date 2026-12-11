//! `tidy dupes` and `tidy dupes-clean`.

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use clap::ValueEnum;
use tidy_core::audit::AuditLog;
use tidy_core::clean::{ExecOptions, OsDisposer};
use tidy_core::dupes::{
    self, plan_from_suggestion, DupeExecutor, DupeOptions, DupePlan, KeepStrategy,
};
use tidy_core::plan::Outcome;
use tidy_core::safety::Policy;
use tidy_core::scan::{CancelToken, NullSink, Progress};

use crate::render;

#[derive(Clone, Copy, ValueEnum)]
pub enum Keep {
    Oldest,
    Newest,
    Shortest,
}

impl From<Keep> for KeepStrategy {
    fn from(k: Keep) -> Self {
        match k {
            Keep::Oldest => KeepStrategy::Oldest,
            Keep::Newest => KeepStrategy::Newest,
            Keep::Shortest => KeepStrategy::ShortestPath,
        }
    }
}

pub struct DupesArgs {
    pub paths: Vec<PathBuf>,
    pub min_size: String,
    pub ignore: Vec<String>,
    pub skip: Vec<String>,
    pub no_default_skips: bool,
    pub json: bool,
    pub top: usize,
    pub keep: Option<Keep>,
    pub save_plan: Option<PathBuf>,
}

/// Parses "1048576", "500k", "1m", "2g" (binary multiples, case-insensitive).
pub fn parse_size(text: &str) -> Result<u64> {
    let t = text.trim().to_lowercase();
    let t = t.trim_end_matches('b');
    let (num, mult) = match t.chars().last() {
        Some('k') => (&t[..t.len() - 1], 1u64 << 10),
        Some('m') => (&t[..t.len() - 1], 1 << 20),
        Some('g') => (&t[..t.len() - 1], 1 << 30),
        _ => (t, 1),
    };
    let n: u64 = num
        .trim()
        .parse()
        .map_err(|_| anyhow!("'{text}' is not a size; use e.g. 500k, 1m, 2g"))?;
    n.checked_mul(mult)
        .ok_or_else(|| anyhow!("'{text}' is too large"))
}

/// One short status line for the terminal.
pub fn progress_line(phase: &str, seen: u64, bytes: u64, path: &std::path::Path) -> String {
    let what = match phase {
        "dupes:size" => "Scanning folders",
        "dupes:partial" => "Comparing file edges",
        "dupes:full" => "Verifying content",
        _ => "Working",
    };
    let mut name = path.display().to_string();
    if name.chars().count() > 50 {
        let tail: String = name
            .chars()
            .rev()
            .take(47)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        name = format!("...{tail}");
    }
    format!(
        "{what}: {seen} files, {} - {name}",
        render::human_bytes(bytes)
    )
}

pub fn cmd_dupes(a: &DupesArgs) -> Result<ExitCode> {
    let mut options = DupeOptions::new(a.paths.clone());
    options.min_size = parse_size(&a.min_size)?.max(1);
    options.ignore = a.ignore.clone();
    if a.no_default_skips {
        options.skip_dir_names.clear();
        options.skip_dot_dirs = false;
        options.skip_repositories = false;
    }
    options.skip_dir_names.extend(a.skip.iter().cloned());

    let policy = Policy::for_selected_roots();
    let tty = std::io::stderr().is_terminal() && !a.json;
    let last = Mutex::new(Instant::now() - Duration::from_secs(1));
    let sink = |p: &Progress<'_>| {
        if !tty {
            return;
        }
        let mut t = last.lock().unwrap();
        if t.elapsed() >= Duration::from_millis(200) {
            *t = Instant::now();
            eprint!(
                "\r\x1b[2K{}",
                progress_line(p.target_id, p.files_seen, p.bytes_found, p.current_path)
            );
        }
    };
    let result = dupes::find(&options, &policy, &sink, &CancelToken::new());
    if tty {
        eprint!("\r\x1b[2K");
    }
    let result = result?;

    if a.json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print!("{}", render::render_dupes(&result, a.top));
    }

    if let Some(file) = &a.save_plan {
        let keep = a
            .keep
            .ok_or_else(|| anyhow!("--save-plan needs --keep oldest|newest|shortest"))?;
        let roots: Vec<PathBuf> = a
            .paths
            .iter()
            .map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()))
            .collect();
        let plan = plan_from_suggestion(&result, &roots, keep.into());
        std::fs::write(file, serde_json::to_string_pretty(&plan)?)
            .with_context(|| format!("could not write {}", file.display()))?;
        eprintln!(
            "Plan written to {}: keeps one copy per group, moves {} files ({}) to the Trash on `tidy dupes-clean --plan {} --yes`. Review it first.",
            file.display(),
            plan.remove_count(),
            render::human_bytes(plan.remove_bytes()),
            file.display()
        );
    }
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_dupes_clean(
    plan_file: &PathBuf,
    yes: bool,
    no_in_use_check: bool,
    disclaimer: &str,
) -> Result<ExitCode> {
    let text = std::fs::read_to_string(plan_file)
        .with_context(|| format!("could not read {}", plan_file.display()))?;
    let plan: DupePlan = serde_json::from_str(&text)
        .with_context(|| format!("{} is not a valid duplicates plan", plan_file.display()))?;
    if plan.groups.is_empty() {
        bail!("the plan has nothing to remove");
    }
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let policy = Policy::for_selected_roots();
    eprintln!(
        "Plan: {} duplicate files ({}) to move to the Trash; one copy of each is kept.",
        plan.remove_count(),
        render::human_bytes(plan.remove_bytes())
    );
    if yes {
        eprintln!("{disclaimer}");
        eprintln!("Audit log: {}", audit.path().display());
    }
    let report = DupeExecutor::new(&policy, &OsDisposer, &audit)
        .with_options(ExecOptions {
            dry_run: !yes,
            detect_in_use: !no_in_use_check,
            ..Default::default()
        })
        .run(&plan, &NullSink, &CancelToken::new())?;
    print!("{}", render::render_clean(&report));
    if !yes {
        println!(
            "Re-run with --yes to carry this out. Files go to the Trash, not permanent deletion."
        );
    }
    let failed = report
        .items
        .iter()
        .any(|i| matches!(i.outcome, Outcome::Error { .. }));
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("500k").unwrap(), 500 * 1024);
        assert_eq!(parse_size("1M").unwrap(), 1 << 20);
        assert_eq!(parse_size("2gb").unwrap(), 2 << 30);
        assert!(parse_size("abc").is_err());
        assert!(parse_size("").is_err());
        assert!(parse_size("99999999999999g").is_err());
    }

    #[test]
    fn progress_lines_are_short_and_labelled() {
        let l = progress_line("dupes:full", 3, 2048, std::path::Path::new("/a/b"));
        assert!(l.starts_with("Verifying content: 3 files, 2.0 KiB"));
        let long = "x".repeat(200);
        let l = progress_line("dupes:size", 1, 0, std::path::Path::new(&long));
        assert!(l.contains("...") && l.len() < 120);
        assert!(progress_line("other", 0, 0, std::path::Path::new("")).starts_with("Working"));
    }
}
