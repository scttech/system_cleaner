//! Moving a folder that an uninstaller left behind to the Recycle Bin, when the person asks.
//!
//! Which folders those are is decided by [`crate::insights::leftovers`]. This only acts on
//! one the person picked, and then only if it
//!
//! * sits directly in the folder programs are installed in,
//! * is still marked as uninstalled, with no program in it, at the moment of removal,
//! * is not claimed by anything installed.
//!
//! Settings and data folders are somewhere else, so they are never candidates. Everything
//! goes through [`safety::authorize`] and is moved to the Trash, never deleted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::audit::AuditLog;
use crate::clean::{audit_record, Disposer, ExecError};
use crate::insights::leftovers;
use crate::insights::programs::Program;
use crate::plan::{CleanReport, DeleteMode, ItemReport, Outcome};
use crate::safety::{self, Action, Intent, Policy, Refusal};
use crate::scan::CancelToken;

/// The `target_id` used in reports.
pub const REPORT_ID: &str = "leftovers";

/// Moves the chosen folders to the Trash (or, for a dry run, reports what would happen).
#[allow(clippy::too_many_arguments)]
pub fn remove(
    folders: &[PathBuf],
    programs_dir: &Path,
    installed: &[Program],
    policy: &Policy,
    disposer: &dyn Disposer,
    audit: &AuditLog,
    dry_run: bool,
    cancel: &CancelToken,
) -> Result<CleanReport, ExecError> {
    let mut report = CleanReport {
        dry_run,
        ..Default::default()
    };
    for folder in folders {
        if cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let item = one(folder, programs_dir, installed, policy, disposer, dry_run);
        let logged = if dry_run {
            Ok(())
        } else {
            audit.append(&audit_record(&item, Some(DeleteMode::Trash)))
        };
        report.items.push(item);
        if let Err(source) = logged {
            return Err(ExecError::Audit {
                source,
                report: Box::new(report),
            });
        }
    }
    Ok(report)
}

fn one(
    folder: &Path,
    programs_dir: &Path,
    installed: &[Program],
    policy: &Policy,
    disposer: &dyn Disposer,
    dry_run: bool,
) -> ItemReport {
    let done = |outcome, bytes, freed| ItemReport {
        target_id: REPORT_ID.into(),
        path: folder.to_path_buf(),
        bytes,
        freed,
        outcome,
    };
    let skip = |reason: &str| {
        let reason = reason.into();
        done(Outcome::NoLongerEligible { reason }, 0, 0)
    };

    let roots = [programs_dir.to_path_buf()];
    let intent = Intent {
        action: Action::Trash,
        roots: &roots,
    };
    let authorized = match safety::authorize(folder, &intent, policy) {
        Ok(a) => a,
        Err(Refusal::NotFound) => return done(Outcome::Gone, 0, 0),
        Err(r) => {
            let reason = r.to_string();
            return done(Outcome::RefusedBySafety { reason }, 0, 0);
        }
    };
    let direct = fs::canonicalize(programs_dir)
        .is_ok_and(|root| authorized.path().parent() == Some(root.as_path()));
    if !direct {
        return skip("it is not a program's own folder");
    }
    if !leftovers::is_leftover(folder, installed) {
        return skip("it no longer looks like a leftover");
    }
    let bytes = leftovers::size(authorized.path());
    if dry_run {
        return done(Outcome::WouldClean, bytes, 0);
    }
    match disposer.trash(&authorized) {
        Ok(()) => done(Outcome::Done, bytes, bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => done(Outcome::Gone, bytes, 0),
        Err(e) => {
            let message = e.to_string();
            done(Outcome::Error { message }, bytes, 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::safety::AuthorizedPath;

    #[derive(Default)]
    struct FakeTrash(Mutex<Vec<PathBuf>>);

    impl Disposer for FakeTrash {
        fn delete(&self, _: &AuthorizedPath) -> io::Result<()> {
            panic!("leftovers must never be permanently deleted");
        }
        fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
            self.0.lock().unwrap().push(p.path().to_path_buf());
            fs::remove_dir_all(p.path())
        }
    }

    struct Fx {
        dir: tempfile::TempDir,
        local: PathBuf,
        audit: AuditLog,
        trash: FakeTrash,
    }

    fn fx() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("local");
        fs::create_dir_all(&local).unwrap();
        Fx {
            audit: AuditLog::open(dir.path().join("audit.jsonl")).unwrap(),
            trash: FakeTrash::default(),
            local,
            dir,
        }
    }

    fn leftover(at: &Path) -> PathBuf {
        fs::create_dir_all(at).unwrap();
        fs::write(at.join(".dead"), b" ").unwrap();
        fs::write(at.join("Update.exe"), b"123456789").unwrap();
        at.to_path_buf()
    }

    fn run(f: &Fx, folder: &Path, policy: &Policy, dry_run: bool) -> ItemReport {
        remove(
            &[folder.to_path_buf()],
            &f.local,
            &[],
            policy,
            &f.trash,
            &f.audit,
            dry_run,
            &CancelToken::new(),
        )
        .unwrap()
        .items
        .remove(0)
    }

    #[test]
    fn a_leftover_is_moved_to_the_trash_and_logged() {
        let f = fx();
        let p = leftover(&f.local.join("Agent"));
        let got = run(&f, &p, &Policy::empty(), false);
        assert_eq!((got.outcome, got.freed), (Outcome::Done, 10));
        assert!(!p.exists());
        assert_eq!(f.audit.read_all().unwrap().len(), 1);
    }

    #[test]
    fn a_dry_run_changes_and_logs_nothing() {
        let f = fx();
        let p = leftover(&f.local.join("Agent"));
        let got = run(&f, &p, &Policy::empty(), true);
        assert_eq!(got.outcome, Outcome::WouldClean);
        assert!(p.exists());
        assert!(!f.audit.path().exists());
    }

    #[test]
    fn one_reinstalled_since_it_was_listed_is_left_alone() {
        let f = fx();
        let p = leftover(&f.local.join("Agent"));
        fs::write(p.join("Agent.exe"), b"back").unwrap();
        let got = run(&f, &p, &Policy::empty(), false);
        assert!(matches!(got.outcome, Outcome::NoLongerEligible { .. }));
        assert!(p.exists());
    }

    #[test]
    fn only_a_program_folder_itself_can_be_removed() {
        let f = fx();
        let nested = leftover(&f.local.join("Vendor/Agent"));
        let outside = leftover(&f.dir.path().join("elsewhere"));
        for p in [&nested, &outside, &f.local] {
            let got = run(&f, p, &Policy::empty(), false);
            assert_ne!(got.outcome, Outcome::Done, "{}", p.display());
            assert!(p.exists());
        }
        assert!(f.trash.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_folder_holding_something_excluded_is_refused() {
        let f = fx();
        let p = leftover(&f.local.join("Agent"));
        fs::write(p.join("keep.txt"), b"mine").unwrap();
        let policy = Policy::empty().with_tree(p.join("keep.txt"));
        let got = run(&f, &p, &policy, false);
        assert!(matches!(got.outcome, Outcome::RefusedBySafety { .. }));
        assert!(p.exists());
    }
}
