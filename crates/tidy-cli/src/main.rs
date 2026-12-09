use anyhow::Result;
use clap::Parser;

/// Tidy: a cautious system cleanup utility.
#[derive(Parser)]
#[command(name = "tidy", version)]
struct Cli {}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let _cli = Cli::parse();
    println!("tidy-core {}", tidy_core::VERSION);
    Ok(())
}
