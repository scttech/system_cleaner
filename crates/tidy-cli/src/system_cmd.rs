//! `tidy system`: cleanups the operating system's own tools do, as administrator.

use std::process::ExitCode;

use anyhow::{Context, Result};
use tidy_core::audit::AuditLog;
use tidy_core::system_clean::{self, OsElevator, Outcome};

pub fn cmd_list(json: bool) -> Result<ExitCode> {
    let tasks = system_clean::available();
    if json {
        println!("{}", serde_json::to_string_pretty(&tasks)?);
        return Ok(ExitCode::SUCCESS);
    }
    if tasks.is_empty() {
        println!("There are no system cleanups for this computer.");
        return Ok(ExitCode::SUCCESS);
    }
    for t in &tasks {
        println!(
            "{}: {}\n    {}\n    {}\n",
            t.id, t.name, t.description, t.warning
        );
    }
    println!("These need administrator rights and cannot be undone. Preview with `tidy system run <ID>`.");
    Ok(ExitCode::SUCCESS)
}

pub fn cmd_run(id: &str, yes: bool) -> Result<ExitCode> {
    let tasks = system_clean::available();
    let audit = AuditLog::open_default().context("could not locate the audit log")?;
    let Some(task) = tasks.iter().find(|t| t.id == id) else {
        eprintln!("there is no system cleanup called '{id}'; see `tidy system list`");
        return Ok(ExitCode::FAILURE);
    };
    if !yes {
        println!("DRY RUN: nothing was changed. As administrator, this would run:");
        println!("  {}", task.command_line());
        println!("{}\nRe-run with --yes to carry this out.", task.warning);
        return Ok(ExitCode::SUCCESS);
    }
    eprintln!("{}\nThis cannot be undone.", task.warning);
    if !crate::changes_cmd::confirm(&format!("This will run '{}' as administrator.", task.name))? {
        println!("Cancelled. Nothing was changed.");
        return Ok(ExitCode::SUCCESS);
    }
    Ok(
        match system_clean::run(id, &tasks, &OsElevator, &audit, false)? {
            Outcome::Finished { restart_needed } => {
                if task.interactive {
                    println!("{} was closed.", task.name);
                } else {
                    println!("Done.");
                }
                if restart_needed {
                    println!("Restart your computer to finish.");
                }
                ExitCode::SUCCESS
            }
            Outcome::Declined => {
                println!("Permission was not given. Nothing was changed.");
                ExitCode::FAILURE
            }
            Outcome::Failed { code } => {
                eprintln!("The system tool failed with exit code {code}.");
                ExitCode::FAILURE
            }
            Outcome::WouldRun => ExitCode::SUCCESS,
        },
    )
}
