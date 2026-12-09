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
    },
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
        } => cmd_scan(json, advanced, items),
    }
}

fn cmd_scan(json: bool, advanced: bool, items: bool) -> Result<()> {
    let locations = Locations::detect().context("could not determine your home directory")?;
    let result = scan(
        &targets::builtin(&locations),
        &Policy::for_current_os(),
        &ScanOptions {
            include_advanced: advanced,
        },
        &NullSink,
        &CancelToken::new(),
    )?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print!("{}", render::render_scan(&result, items));
    }
    Ok(())
}
