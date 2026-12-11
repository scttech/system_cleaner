//! System-level cleanup, done by the operating system's own tools.
//!
//! Tidy never runs with administrator rights and ships no program that does. For the few
//! cleanups that need them, it asks the system to run one of its own tools elevated, with a
//! fixed command line. Why, and what was rejected: `docs/ARCHITECTURE.md`, "System cleanup".
//!
//! Nothing here removes a file itself, so there is nothing for `safety::authorize` to check.
//! What keeps it safe is that the list is closed: a caller names a task by id and cannot
//! add a task, a path or an argument.

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};

/// One cleanup the system can do for us.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Task {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// What is lost. Shown before every run.
    pub warning: &'static str,
    /// The tool opens its own window and the person chooses there, so Tidy cannot know
    /// what, if anything, was removed.
    pub interactive: bool,
    #[serde(skip)]
    pub(crate) program: PathBuf,
    #[serde(skip)]
    pub(crate) args: Vec<String>,
}

impl Task {
    /// The exact command, for display.
    pub fn command_line(&self) -> String {
        let mut line = self.program.display().to_string();
        for a in &self.args {
            line.push(' ');
            line.push_str(a);
        }
        line
    }
}

/// How an elevated run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    /// The person said no to the system's permission prompt.
    Declined,
}

/// Runs a program with administrator rights and waits for it. A trait so tests never
/// elevate anything.
pub trait Elevator {
    fn run(&self, program: &Path, args: &[String]) -> io::Result<Exit>;
}

/// Asks through the system's own permission prompt (UAC, or polkit on Linux).
pub struct OsElevator;

impl Elevator for OsElevator {
    fn run(&self, program: &Path, args: &[String]) -> io::Result<Exit> {
        crate::platform::run_elevated(program, args)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    /// Dry run.
    WouldRun,
    Finished {
        restart_needed: bool,
    },
    /// The permission prompt was declined, so nothing ran.
    Declined,
    Failed {
        code: i32,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum SystemCleanError {
    #[error("there is no system cleanup called '{0}' on this computer")]
    Unknown(String),
    #[error("the system tool could not be started: {0}")]
    Start(io::Error),
    #[error(transparent)]
    Audit(#[from] AuditError),
}

/// The cleanups this computer offers. Empty where there are none (macOS).
pub fn available() -> Vec<Task> {
    crate::platform::system_tasks()
}

/// Windows: "the operation succeeded, restart to finish".
const RESTART_NEEDED: i32 = 3010;

/// Runs the task called `id`. With `dry_run` nothing is started and nothing is recorded.
/// Otherwise the audit log is written *before* the tool starts, so nothing runs that could
/// not be recorded.
pub fn run(
    id: &str,
    tasks: &[Task],
    elevator: &dyn Elevator,
    audit: &AuditLog,
    dry_run: bool,
) -> Result<Outcome, SystemCleanError> {
    let task = tasks
        .iter()
        .find(|t| t.id == id)
        .ok_or_else(|| SystemCleanError::Unknown(id.to_string()))?;
    if dry_run {
        return Ok(Outcome::WouldRun);
    }
    let command = task.command_line();
    let record = |outcome| {
        AuditRecord::new(
            AuditAction::SystemTool,
            Path::new(&command),
            0,
            None,
            outcome,
        )
    };
    audit.append(&record(AuditOutcome::Started))?;
    let exit = match elevator.run(&task.program, &task.args) {
        Ok(exit) => exit,
        Err(e) => {
            audit.append(&record(AuditOutcome::Error).with_error(e.to_string()))?;
            return Err(SystemCleanError::Start(e));
        }
    };
    let (outcome, entry) = match exit {
        Exit::Code(code @ (0 | RESTART_NEEDED)) => (
            Outcome::Finished {
                restart_needed: code == RESTART_NEEDED,
            },
            record(AuditOutcome::Done),
        ),
        Exit::Code(code) => (
            Outcome::Failed { code },
            record(AuditOutcome::Error).with_error(format!("exit code {code}")),
        ),
        Exit::Declined => (
            Outcome::Declined,
            record(AuditOutcome::Skipped).with_error("permission was not given"),
        ),
    };
    audit.append(&entry)?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    struct Fake {
        exit: Option<Exit>,
        calls: RefCell<Vec<(PathBuf, Vec<String>)>>,
    }

    impl Fake {
        fn new(exit: Option<Exit>) -> Self {
            Self {
                exit,
                calls: RefCell::default(),
            }
        }
    }

    impl Elevator for Fake {
        fn run(&self, program: &Path, args: &[String]) -> io::Result<Exit> {
            self.calls
                .borrow_mut()
                .push((program.to_path_buf(), args.to_vec()));
            self.exit.ok_or_else(|| io::Error::other("no such tool"))
        }
    }

    fn tasks() -> Vec<Task> {
        vec![Task {
            id: "a",
            name: "A",
            description: "Does A.",
            warning: "A is lost.",
            interactive: false,
            program: PathBuf::from("/system/tool"),
            args: vec!["--clean".into()],
        }]
    }

    fn log() -> (tempfile::TempDir, AuditLog) {
        let d = tempfile::tempdir().unwrap();
        let log = AuditLog::open(d.path().join("audit.jsonl")).unwrap();
        (d, log)
    }

    fn outcomes(log: &AuditLog) -> Vec<AuditOutcome> {
        log.read_all().unwrap().iter().map(|r| r.outcome).collect()
    }

    #[test]
    fn dry_run_starts_and_records_nothing() {
        let (_d, log) = log();
        let fake = Fake::new(Some(Exit::Code(0)));
        let got = run("a", &tasks(), &fake, &log, true).unwrap();
        assert_eq!(got, Outcome::WouldRun);
        assert!(fake.calls.borrow().is_empty());
        assert!(!log.path().exists());
    }

    #[test]
    fn runs_exactly_the_fixed_command_and_records_both_ends() {
        let (_d, log) = log();
        let fake = Fake::new(Some(Exit::Code(0)));
        let got = run("a", &tasks(), &fake, &log, false).unwrap();
        assert_eq!(
            got,
            Outcome::Finished {
                restart_needed: false
            }
        );
        assert_eq!(
            *fake.calls.borrow(),
            [(PathBuf::from("/system/tool"), vec!["--clean".to_string()])]
        );
        assert_eq!(outcomes(&log), [AuditOutcome::Started, AuditOutcome::Done]);
        assert!(log.read_all().unwrap()[0].path.ends_with("--clean"));
    }

    #[test]
    fn unknown_ids_run_nothing() {
        let (_d, log) = log();
        let fake = Fake::new(Some(Exit::Code(0)));
        for id in ["b", "", "a --extra", "/system/tool"] {
            assert!(matches!(
                run(id, &tasks(), &fake, &log, false),
                Err(SystemCleanError::Unknown(_))
            ));
        }
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn nothing_runs_if_it_cannot_be_recorded() {
        let d = tempfile::tempdir().unwrap();
        // A folder where the log file should be.
        let log = AuditLog::open(d.path()).unwrap();
        let fake = Fake::new(Some(Exit::Code(0)));
        assert!(matches!(
            run("a", &tasks(), &fake, &log, false),
            Err(SystemCleanError::Audit(_))
        ));
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn every_ending_is_reported_and_recorded() {
        for (exit, want, recorded) in [
            (
                Exit::Code(3010),
                Outcome::Finished {
                    restart_needed: true,
                },
                AuditOutcome::Done,
            ),
            (
                Exit::Code(5),
                Outcome::Failed { code: 5 },
                AuditOutcome::Error,
            ),
            (Exit::Declined, Outcome::Declined, AuditOutcome::Skipped),
        ] {
            let (_d, log) = log();
            let got = run("a", &tasks(), &Fake::new(Some(exit)), &log, false).unwrap();
            assert_eq!(got, want);
            assert_eq!(outcomes(&log), [AuditOutcome::Started, recorded]);
        }
    }

    #[test]
    fn a_tool_that_will_not_start_is_an_error() {
        let (_d, log) = log();
        assert!(matches!(
            run("a", &tasks(), &Fake::new(None), &log, false),
            Err(SystemCleanError::Start(_))
        ));
        assert_eq!(outcomes(&log), [AuditOutcome::Started, AuditOutcome::Error]);
    }

    #[test]
    fn the_real_list_is_well_formed() {
        let all = available();
        let mut ids: Vec<_> = all.iter().map(|t| t.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len(), "ids are unique");
        for t in &all {
            assert!(t.program.is_absolute(), "{}: never search PATH", t.id);
            assert!(t.program.is_file(), "{}: only offer tools that exist", t.id);
            assert!(!t.warning.is_empty());
        }
    }
}
