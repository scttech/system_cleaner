mod age;
mod render;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use tidy_core::safety::Policy;
use tidy_core::scan::{scan, CancelToken, NullSink, ScanOptions};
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
    },
    /// List the cleanup targets, their ids, risk levels and default minimum ages.
    Targets,
}

fn main() -> Result<()> {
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
        } => cmd_scan(&ScanArgs {
            json,
            advanced,
            items,
            min_age,
            min_age_for,
            no_in_use_check,
        }),
        Command::Targets => cmd_targets(),
    }
}

struct ScanArgs {
    json: bool,
    advanced: bool,
    items: bool,
    min_age: Option<String>,
    min_age_for: Vec<String>,
    no_in_use_check: bool,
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
    Ok(())
}

fn cmd_targets() -> Result<()> {
    print!(
        "{}",
        render::render_targets(&targets::builtin(&locations()?))
    );
    Ok(())
}
