//! `tidy usage`: where the disk space goes. Read-only.

use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;
use tidy_core::scan::{CancelToken, NullSink};
use tidy_core::usage;

use crate::render::human_bytes;

pub fn cmd_usage(path: &Path, top: usize, json: bool) -> Result<ExitCode> {
    let measured = usage::analyze(path, &NullSink, &CancelToken::new())?;
    let view = measured
        .view(0)
        .expect("the root is always a folder in the result");
    let largest = measured.largest_files(top);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "folder": view,
                "largest_files": largest,
            }))?
        );
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "{}: {} in {} files",
        view.path,
        human_bytes(view.bytes),
        view.files
    );
    println!("\nBiggest items:");
    for e in view.entries.iter().take(top) {
        let slash = if e.kind == usage::Kind::Folder {
            std::path::MAIN_SEPARATOR_STR
        } else {
            ""
        };
        println!("  {:>10}  {}{slash}", human_bytes(e.bytes), e.name);
    }
    println!("\nLargest files:");
    for f in &largest {
        println!("  {:>10}  {}", human_bytes(f.bytes), f.path);
    }
    if view.skipped > 0 {
        println!(
            "\n{} links or unreadable folders were not counted.",
            view.skipped
        );
    }
    Ok(ExitCode::SUCCESS)
}
