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
                "explanation": measured.explain(&std::env::var("USERNAME").unwrap_or_default()),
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
    let me = std::env::var("USERNAME").unwrap_or_default();
    let explanation = measured.explain(&me);
    if let Some(d) = explanation.drive {
        println!(
            "Drive: {} used of {}, {} free. {} of the used space could not be seen.",
            human_bytes(d.used),
            human_bytes(d.total),
            human_bytes(d.free),
            human_bytes(d.unseen)
        );
    }
    if !explanation.findings.is_empty() {
        println!("\nWhat is using your space:");
        for f in &explanation.findings {
            println!("  {:>10}  {}  ({})", human_bytes(f.bytes), f.title, f.path);
            println!("              {}", f.advice);
            for p in &f.parts {
                println!("                {:>10}  {}", human_bytes(p.bytes), p.name);
            }
            for c in &f.commands {
                println!("              > {}    ({})", c.run, c.does);
            }
        }
    }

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
