mod age;
mod changes_cmd;
mod dupes_cmd;
mod leftovers_cmd;
mod old_cmd;
mod privacy_cmd;
mod render;
mod shortcuts_cmd;
mod system_cmd;
mod usage_cmd;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use tidy_core::audit::AuditLog;
use tidy_core::clean::{ExecOptions, Executor, OsDisposer};
use tidy_core::plan::{CleanPlan, Outcome};
use tidy_core::safety::Policy;
use tidy_core::scan::{scan, CancelToken, NullSink, ScanOptions};
use tidy_core::schedule::{self, EmailStatus};
use tidy_core::targets::{self, Locations};

/// Tidy: a cautious system cleanup utility.
#[derive(Parser)]
#[command(name = "tidy", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Look for reclaimable junk. Read-only: nothing is modified.
    Scan {
        /// Print the full result as JSON.
        #[arg(long)]
        json: bool,
        /// Also scan Advanced targets.
        #[arg(long)]
        advanced: bool,
        /// List the largest items in each category.
        #[arg(long, conflicts_with = "json")]
        items: bool,
        /// Minimum age for every target, e.g. 12h, 3d, 2w, or 0 for no minimum.
        #[arg(long, value_name = "AGE")]
        min_age: Option<String>,
        /// Minimum age for one target, e.g. win.temp=0. Repeatable. See `tidy targets`.
        #[arg(long, value_name = "TARGET=AGE")]
        min_age_for: Vec<String>,
        /// Do not check whether files are open in another program.
        #[arg(long)]
        no_in_use_check: bool,
        /// Write a cleanup plan (the Safe items) to this file for `tidy clean`.
        #[arg(long, value_name = "FILE")]
        save_plan: Option<PathBuf>,
        /// Add this whole target to the saved plan, e.g. dev.npm. Repeatable.
        #[arg(long, value_name = "TARGET")]
        include_target: Vec<String>,
        /// Leave this target out of the saved plan. Repeatable.
        #[arg(long, value_name = "TARGET")]
        exclude_target: Vec<String>,
        /// Leave this path (and everything under it) out of the saved plan. Repeatable.
        #[arg(long, value_name = "PATH")]
        exclude_path: Vec<PathBuf>,
    },
    /// Carry out a saved plan. Without --yes this is a dry run and nothing is changed.
    Clean {
        /// The plan written by `tidy scan --save-plan`.
        #[arg(long, value_name = "FILE")]
        plan: PathBuf,
        /// Actually remove things. Without this, only report what would happen.
        #[arg(long)]
        yes: bool,
        /// Must match the ages used for the scan, e.g. 12h, 3d, or 0.
        #[arg(long, value_name = "AGE")]
        min_age: Option<String>,
        /// Per-target age, e.g. win.temp=0. Repeatable.
        #[arg(long, value_name = "TARGET=AGE")]
        min_age_for: Vec<String>,
        /// Do not check whether files are open in another program.
        #[arg(long)]
        no_in_use_check: bool,
    },
    /// Find byte-identical duplicate files. Read-only: nothing is modified.
    Dupes {
        /// Folders to search.
        #[arg(required = true, value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Ignore files smaller than this, e.g. 500k, 1m, 2g.
        #[arg(long, default_value = "1m", value_name = "SIZE")]
        min_size: String,
        /// Ignore files whose full path matches this glob, e.g. "**/*.iso". Repeatable.
        #[arg(long, value_name = "GLOB")]
        ignore: Vec<String>,
        /// Also skip folders with this name. Repeatable.
        #[arg(long, value_name = "NAME")]
        skip: Vec<String>,
        /// Search folders that are skipped by default (dot folders, node_modules, AppData, ...).
        #[arg(long)]
        no_default_skips: bool,
        /// Print the full result as JSON.
        #[arg(long)]
        json: bool,
        /// How many groups to list (largest first).
        #[arg(long, default_value_t = 20, value_name = "N")]
        top: usize,
        /// Which copy a saved plan keeps.
        #[arg(long, value_enum, requires = "save_plan")]
        keep: Option<dupes_cmd::Keep>,
        /// Write a removal plan to this file for `tidy dupes-clean` (needs --keep).
        #[arg(long, value_name = "FILE", requires = "keep")]
        save_plan: Option<PathBuf>,
    },
    /// Move the duplicates in a saved plan to the Trash. Without --yes this is a dry run.
    DupesClean {
        /// The plan written by `tidy dupes --save-plan`.
        #[arg(long, value_name = "FILE")]
        plan: PathBuf,
        /// Actually move files to the Trash. Without this, only report what would happen.
        #[arg(long)]
        yes: bool,
        /// Do not check whether files are open in another program.
        #[arg(long)]
        no_in_use_check: bool,
    },
    /// Find large files that have not changed in a long time. Read-only unless --remove
    /// is given.
    Old {
        /// Folders to search.
        #[arg(required = true, value_name = "PATH")]
        paths: Vec<PathBuf>,
        /// Ignore files smaller than this, e.g. 500m, 1g.
        #[arg(long, default_value = "100m", value_name = "SIZE")]
        min_size: String,
        /// Only files not modified or created for this long, e.g. 180d, 52w.
        #[arg(long, default_value = "365d", value_name = "AGE")]
        older_than: String,
        /// How many files to list (largest first).
        #[arg(long, default_value_t = 30, value_name = "N")]
        top: usize,
        /// Print the full result as JSON.
        #[arg(long, conflicts_with = "remove")]
        json: bool,
        /// Move this file (one of those found) to the Trash. Repeatable. A preview
        /// without --yes.
        #[arg(long, value_name = "FILE")]
        remove: Vec<PathBuf>,
        /// Actually move the files named with --remove.
        #[arg(long, requires = "remove")]
        yes: bool,
    },
    /// See and switch off programs that start at login. Only an entry whose program is
    /// gone can be removed.
    #[command(subcommand)]
    Startup(StartupCmd),
    /// Opt-in cleanup of stale registry entries (current user only), with backup and undo.
    #[command(subcommand)]
    Registry(RegistryCmd),
    /// Find shortcuts that point nowhere, and remove them if you want (Windows).
    #[command(subcommand)]
    Shortcuts(ShortcutsCmd),
    /// Find folders uninstalled programs left behind, and remove them if you want (Windows).
    #[command(subcommand)]
    Leftovers(LeftoversCmd),
    /// Clear browser cookies and history, if you choose to.
    #[command(subcommand)]
    Privacy(PrivacyCmd),
    /// Clean up system files using your system's own tools (needs administrator rights).
    #[command(subcommand)]
    System(SystemCmd),
    /// Show how much has been cleaned up so far. Read-only.
    Summary {
        /// Print as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List changes that can be undone.
    History {
        /// Print as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Reverse a change from `tidy history`. Without --yes this is a preview.
    Undo {
        /// The change id.
        id: String,
        /// Actually undo it.
        #[arg(long)]
        yes: bool,
    },
    /// Read-only facts about memory use and stale registry entries. Changes nothing.
    Insights {
        /// Print the full result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show what is taking up space in a drive or folder. Read-only.
    Usage {
        /// The drive or folder to measure.
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// How many items to list.
        #[arg(long, default_value_t = 15, value_name = "N")]
        top: usize,
        /// Print the result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List the cleanup targets, their ids, risk levels and default minimum ages.
    Targets,
    /// What a schedule runs: scan with the app's settings and email the report if that is
    /// turned on. Changes none of your files.
    ScheduledScan {
        /// Do not send email, even if it is turned on.
        #[arg(long)]
        no_email: bool,
    },
}

#[derive(Subcommand)]
enum SystemCmd {
    /// Show the cleanups this computer offers. Read-only.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Run one as administrator. Without --yes this is a preview.
    Run {
        /// An id from `system list`.
        id: String,
        /// Actually run it. Cannot be undone.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum PrivacyCmd {
    /// Show what can be cleared, and its id. Read-only.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Move the chosen data to the Trash. Without --yes this is a preview.
    Clear {
        /// Ids from `privacy list`, for example chrome/Default/history.
        #[arg(required = true)]
        ids: Vec<String>,
        /// Actually clear it.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum LeftoversCmd {
    /// Show leftover folders. Read-only.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Move them to the Recycle Bin. Without --yes this is a preview.
    Clean {
        /// Actually move them.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum ShortcutsCmd {
    /// Show broken shortcuts. Read-only.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Move your broken shortcuts to the Recycle Bin. Without --yes this is a preview.
    Clean {
        /// Actually move them.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum RegistryCmd {
    /// Show stale entries that could be cleaned. Read-only.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Remove them, after backing them up. Without --yes this is a preview.
    Clean {
        /// Actually remove the entries (asks for confirmation in a terminal).
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum StartupCmd {
    /// List startup entries and whether each is enabled. Read-only.
    List {
        /// Print the full result as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Stop an entry from starting at login. Reversible with `enable`.
    Disable {
        /// The entry id shown by `tidy startup list`.
        id: String,
        /// Actually make the change. Without this, only show what would happen.
        #[arg(long)]
        yes: bool,
    },
    /// Remove an entry whose program no longer exists (Windows). Backed up, so
    /// `tidy undo` can put it back.
    Remove {
        /// The entry id shown by `tidy startup list`.
        id: String,
        /// Actually remove it. Without this, only show what would happen.
        #[arg(long)]
        yes: bool,
    },
    /// Let a disabled entry start at login again.
    Enable {
        /// The entry id shown by `tidy startup list`.
        id: String,
        /// Actually make the change. Without this, only show what would happen.
        #[arg(long)]
        yes: bool,
    },
}

fn cmd_startup(cmd: StartupCmd) -> Result<ExitCode> {
    use tidy_core::startup::{self, ApplyError, StartupError};
    let Some(backend) = startup::backend() else {
        bail!("startup entries are not supported on this system");
    };
    let (id, enabled, yes) = match cmd {
        StartupCmd::List { json } => {
            let entries = backend.list()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&entries)?);
            } else {
                let programs = tidy_core::insights::programs::report(&entries);
                print!("{}", render::render_startup(&entries, &programs));
            }
            return Ok(ExitCode::SUCCESS);
        }
        StartupCmd::Remove { id, yes } => return cmd_startup_remove(&id, yes),
        StartupCmd::Disable { id, yes } => (id, false, yes),
        StartupCmd::Enable { id, yes } => (id, true, yes),
    };
    let Some(entry) = backend.list()?.into_iter().find(|e| e.id == id) else {
        eprintln!("no startup entry with id '{id}'");
        return Ok(ExitCode::FAILURE);
    };
    let verb = if enabled { "enable" } else { "disable" };
    if !yes {
        println!(
            "DRY RUN: nothing was changed. This would {verb} '{}' ({}). Re-run with --yes. It can be undone with `tidy undo`.",
            entry.name, entry.command
        );
        return Ok(ExitCode::SUCCESS);
    }
    if !changes_cmd::confirm(&format!("This will {verb} '{}'.", entry.name))? {
        println!("Cancelled. Nothing was changed.");
        return Ok(ExitCode::SUCCESS);
    }
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let journal = tidy_core::journal::Journal::open_default()?;
    match startup::apply(backend.as_ref(), &audit, &journal, &id, enabled) {
        Ok(()) => {
            let (done, undo) = if enabled {
                ("enabled", "disable")
            } else {
                ("disabled", "enable")
            };
            println!("{id} is now {done}. Undo with `tidy startup {undo} {id} --yes`, or see `tidy history`.");
            Ok(ExitCode::SUCCESS)
        }
        Err(ApplyError::Startup(
            e
            @ (StartupError::NotFound(_) | StartupError::ReadOnly(_) | StartupError::InvalidId(_)),
        )) => {
            eprintln!("{e}");
            Ok(ExitCode::FAILURE)
        }
        Err(e) => Err(e.into()),
    }
}

fn cmd_startup_remove(id: &str, yes: bool) -> Result<ExitCode> {
    use tidy_core::startup;
    let Some(backend) = startup::remover() else {
        bail!("removing startup entries is only supported on Windows");
    };
    let Some(entry) = backend.list()?.into_iter().find(|e| e.id == id) else {
        eprintln!("no startup entry with id '{id}'");
        return Ok(ExitCode::FAILURE);
    };
    if !startup::can_remove(&entry) {
        eprintln!(
            "'{}' cannot be removed: only your own entries whose program is gone can be. Use `tidy startup disable` instead.",
            entry.name
        );
        return Ok(ExitCode::FAILURE);
    }
    if !yes {
        println!(
            "DRY RUN: nothing was changed. This would remove '{}', which runs a program that is gone:\n  {}\nRe-run with --yes. It can be undone with `tidy undo`.",
            entry.name, entry.command
        );
        return Ok(ExitCode::SUCCESS);
    }
    if !changes_cmd::confirm(&format!("This will remove '{}'.", entry.name))? {
        println!("Cancelled. Nothing was changed.");
        return Ok(ExitCode::SUCCESS);
    }
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let journal = tidy_core::journal::Journal::open_default()?;
    let change = startup::remove(backend.as_ref(), &OsDisposer, &audit, &journal, id)?;
    println!("Removed. Undo with `tidy undo {} --yes`.", change.id);
    Ok(ExitCode::SUCCESS)
}

fn main() -> Result<ExitCode> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    match Cli::parse().command {
        Command::Scan {
            json,
            advanced,
            items,
            min_age,
            min_age_for,
            no_in_use_check,
            save_plan,
            include_target,
            exclude_target,
            exclude_path,
        } => {
            cmd_scan(&ScanArgs {
                json,
                advanced,
                items,
                min_age,
                min_age_for,
                no_in_use_check,
                save_plan,
                include_target,
                exclude_target,
                exclude_path,
            })?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Clean {
            plan,
            yes,
            min_age,
            min_age_for,
            no_in_use_check,
        } => cmd_clean(
            &plan,
            yes,
            min_age.as_deref(),
            &min_age_for,
            no_in_use_check,
        ),
        Command::Dupes {
            paths,
            min_size,
            ignore,
            skip,
            no_default_skips,
            json,
            top,
            keep,
            save_plan,
        } => dupes_cmd::cmd_dupes(&dupes_cmd::DupesArgs {
            paths,
            min_size,
            ignore,
            skip,
            no_default_skips,
            json,
            top,
            keep,
            save_plan,
        }),
        Command::DupesClean {
            plan,
            yes,
            no_in_use_check,
        } => dupes_cmd::cmd_dupes_clean(&plan, yes, no_in_use_check, DISCLAIMER),
        Command::Startup(cmd) => cmd_startup(cmd),
        Command::Registry(RegistryCmd::List { json }) => changes_cmd::cmd_registry_list(json),
        Command::Registry(RegistryCmd::Clean { yes }) => {
            changes_cmd::cmd_registry_clean(yes, DISCLAIMER)
        }
        Command::Shortcuts(ShortcutsCmd::List { json }) => shortcuts_cmd::cmd_list(json),
        Command::Shortcuts(ShortcutsCmd::Clean { yes }) => shortcuts_cmd::cmd_clean(yes),
        Command::Leftovers(LeftoversCmd::List { json }) => leftovers_cmd::cmd_list(json),
        Command::Leftovers(LeftoversCmd::Clean { yes }) => leftovers_cmd::cmd_clean(yes),
        Command::Privacy(PrivacyCmd::List { json }) => privacy_cmd::cmd_list(json),
        Command::Privacy(PrivacyCmd::Clear { ids, yes }) => privacy_cmd::cmd_clear(ids, yes),
        Command::System(SystemCmd::List { json }) => system_cmd::cmd_list(json),
        Command::System(SystemCmd::Run { id, yes }) => system_cmd::cmd_run(&id, yes),
        Command::Summary { json } => changes_cmd::cmd_summary(json),
        Command::History { json } => changes_cmd::cmd_history(json),
        Command::Old {
            paths,
            min_size,
            older_than,
            top,
            json,
            remove,
            yes,
        } => old_cmd::cmd_old(old_cmd::OldArgs {
            paths,
            min_size,
            older_than,
            top,
            json,
            remove,
            yes,
        }),
        Command::Usage { path, top, json } => usage_cmd::cmd_usage(&path, top, json),
        Command::Undo { id, yes } => changes_cmd::cmd_undo(&id, yes),
        Command::Insights { json } => {
            let memory = tidy_core::insights::memory::report();
            let registry = tidy_core::insights::registry::report();
            let shortcuts = tidy_core::insights::shortcuts::report();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "memory": memory,
                        "registry": registry,
                        "shortcuts": shortcuts,
                    }))?
                );
            } else {
                print!(
                    "{}",
                    render::render_insights(memory.as_ref(), registry.as_ref(), shortcuts.as_ref())
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Targets => {
            cmd_targets()?;
            Ok(ExitCode::SUCCESS)
        }
        Command::ScheduledScan { no_email } => cmd_scheduled_scan(!no_email),
    }
}

fn cmd_scheduled_scan(allow_email: bool) -> Result<ExitCode> {
    let summary = tidy_notify::scheduled_scan(allow_email)?;
    let (subject, body) = schedule::report_text(&summary);
    println!("{subject}\n\n{body}");
    match summary.email {
        EmailStatus::NotSent => println!("No email was sent."),
        EmailStatus::Sent => println!("The report was emailed."),
        EmailStatus::Failed { reason } => {
            eprintln!("The report could not be emailed: {reason}");
            return Ok(ExitCode::FAILURE);
        }
    }
    Ok(ExitCode::SUCCESS)
}

struct ScanArgs {
    json: bool,
    advanced: bool,
    items: bool,
    min_age: Option<String>,
    min_age_for: Vec<String>,
    no_in_use_check: bool,
    save_plan: Option<PathBuf>,
    include_target: Vec<String>,
    exclude_target: Vec<String>,
    exclude_path: Vec<PathBuf>,
}

fn locations() -> Result<Locations> {
    Locations::detect().context("could not determine your home directory")
}

fn cmd_scan(args: &ScanArgs) -> Result<()> {
    let targets = targets::builtin(&locations()?);
    let ids: Vec<&str> = targets.iter().map(|t| t.id.as_str()).collect();
    let ages = age::build_policy(args.min_age.as_deref(), &args.min_age_for, &ids)?;
    let result = scan(
        &targets,
        &Policy::for_current_os(),
        &ScanOptions {
            include_advanced: args.advanced,
            ages,
            detect_in_use: !args.no_in_use_check,
        },
        &NullSink,
        &CancelToken::new(),
    )?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print!("{}", render::render_scan(&result, args.items));
    }
    if let Some(file) = &args.save_plan {
        for id in args.include_target.iter().chain(&args.exclude_target) {
            if !ids.contains(&id.as_str()) {
                bail!("unknown target '{id}' (run `tidy targets` to list them)");
            }
        }
        let mut plan = CleanPlan::default_selection(&result);
        for id in &args.include_target {
            plan = plan.with_target_from(&result, id);
        }
        for id in &args.exclude_target {
            plan = plan.without_target(id);
        }
        for path in &args.exclude_path {
            plan = plan.without_path(path);
        }
        std::fs::write(file, serde_json::to_string_pretty(&plan)?)
            .with_context(|| format!("could not write {}", file.display()))?;
        eprintln!(
            "Saved a plan of {} items ({}) to {}. Review it, then run: tidy clean --plan {}",
            plan.items.len(),
            render::human_bytes(plan.total_bytes()),
            file.display(),
            file.display()
        );
    } else if !args.include_target.is_empty()
        || !args.exclude_target.is_empty()
        || !args.exclude_path.is_empty()
    {
        bail!("--include-target, --exclude-target and --exclude-path only apply with --save-plan");
    }
    Ok(())
}

const DISCLAIMER: &str = "Provided \"AS IS\" with no warranty or guarantee. Use at your own risk. Review all changes before cleaning and keep backups of important data.";

fn cmd_clean(
    plan_file: &PathBuf,
    yes: bool,
    min_age: Option<&str>,
    min_age_for: &[String],
    no_in_use_check: bool,
) -> Result<ExitCode> {
    let text = std::fs::read_to_string(plan_file)
        .with_context(|| format!("could not read {}", plan_file.display()))?;
    let plan: CleanPlan = serde_json::from_str(&text)
        .with_context(|| format!("{} is not a valid Tidy plan", plan_file.display()))?;
    let targets = targets::builtin(&locations()?);
    let ids: Vec<&str> = targets.iter().map(|t| t.id.as_str()).collect();
    let ages = age::build_policy(min_age, min_age_for, &ids)?;
    let policy = Policy::for_current_os();
    let audit = AuditLog::open_default().context("could not locate the audit log")?;

    eprintln!(
        "Plan: {} items, {} as scanned.",
        plan.items.len(),
        render::human_bytes(plan.total_bytes())
    );
    if yes {
        eprintln!("{DISCLAIMER}");
        eprintln!("Audit log: {}", audit.path().display());
    }
    let report = Executor::new(&targets, &policy, &OsDisposer, &audit)
        .with_options(ExecOptions {
            dry_run: !yes,
            ages,
            detect_in_use: !no_in_use_check,
        })
        .run(&plan, &NullSink, &CancelToken::new())?;
    print!("{}", render::render_clean(&report));
    if !yes {
        println!("Re-run with --yes to carry this out.");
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

fn cmd_targets() -> Result<()> {
    print!(
        "{}",
        render::render_targets(&targets::builtin(&locations()?))
    );
    Ok(())
}
