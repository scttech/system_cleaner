//! Moving broken shortcuts to the Recycle Bin, when the person asks.
//!
//! Which shortcuts are broken is decided by [`crate::insights::shortcuts`]. This only acts
//! on ones the person picked, and then only if each is
//!
//! * a `.lnk` file in one of their own shortcut folders (Desktop, Start Menu, Recent),
//! * not in the Startup folder, because startup entries are handled by [`crate::startup`],
//! * still broken at the moment of removal.
//!
//! Everything goes through [`safety::authorize`] and is moved to the Trash, never deleted.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::audit::AuditLog;
use crate::clean::{audit_record, Disposer, ExecError};
use crate::insights::shortcuts::{broken_target, is_lnk};
use crate::plan::{CleanReport, DeleteMode, ItemReport, Outcome};
use crate::safety::{self, Action, Intent, Policy, Refusal};
use crate::scan::CancelToken;

/// The `target_id` used in reports.
pub const REPORT_ID: &str = "shortcuts";

/// Where shortcuts may be removed from.
#[derive(Debug, Clone)]
pub struct ShortcutDirs {
    /// The person's own shortcut folders.
    pub removable: Vec<PathBuf>,
    /// Folders inside those that are left alone (Startup).
    pub keep: Vec<PathBuf>,
}

impl ShortcutDirs {
    /// The current user's folders. `None` where shortcuts in this form do not exist.
    pub fn system() -> Option<Self> {
        if !cfg!(windows) {
            return None;
        }
        let windows = dirs::data_dir()?.join("Microsoft").join("Windows");
        let programs = windows.join("Start Menu").join("Programs");
        let mut removable = vec![programs.clone(), windows.join("Recent")];
        removable.extend(dirs::desktop_dir());
        Some(Self {
            removable,
            keep: vec![programs.join("Startup")],
        })
    }

    /// Whether the shortcut at `path` is one that may be removed.
    pub fn allows(&self, path: &Path) -> bool {
        self.removable.iter().any(|r| path.starts_with(r))
            && !self.keep.iter().any(|k| path.starts_with(k))
    }
}

/// Moves the chosen shortcuts to the Trash (or, for a dry run, reports what would happen).
pub fn remove(
    paths: &[PathBuf],
    dirs: &ShortcutDirs,
    policy: &Policy,
    disposer: &dyn Disposer,
    audit: &AuditLog,
    dry_run: bool,
    cancel: &CancelToken,
) -> Result<CleanReport, ExecError> {
    let mut policy = policy.clone();
    for k in &dirs.keep {
        policy.add_tree(k);
    }
    let mut report = CleanReport {
        dry_run,
        ..Default::default()
    };
    for path in paths {
        if cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let item = one(path, dirs, &policy, disposer, dry_run);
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
    path: &Path,
    dirs: &ShortcutDirs,
    policy: &Policy,
    disposer: &dyn Disposer,
    dry_run: bool,
) -> ItemReport {
    let bytes = fs::symlink_metadata(path).map(|m| m.len()).unwrap_or(0);
    let done = |outcome, freed| ItemReport {
        target_id: REPORT_ID.into(),
        path: path.to_path_buf(),
        bytes,
        freed,
        outcome,
    };
    let skip = |reason: &str| {
        done(
            Outcome::NoLongerEligible {
                reason: reason.into(),
            },
            0,
        )
    };

    let intent = Intent {
        action: Action::Trash,
        roots: &dirs.removable,
    };
    let authorized = match safety::authorize(path, &intent, policy) {
        Ok(a) => a,
        Err(Refusal::NotFound) => return done(Outcome::Gone, 0),
        Err(r) => {
            return done(
                Outcome::RefusedBySafety {
                    reason: r.to_string(),
                },
                0,
            )
        }
    };
    if !is_lnk(authorized.path()) || !authorized.path().is_file() {
        return skip("it is not a shortcut");
    }
    if broken_target(authorized.path()).is_none() {
        return skip("it no longer looks broken");
    }
    if dry_run {
        return done(Outcome::WouldClean, 0);
    }
    match disposer.trash(&authorized) {
        Ok(()) => done(Outcome::Done, bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => done(Outcome::Gone, 0),
        Err(e) => done(
            Outcome::Error {
                message: e.to_string(),
            },
            0,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::insights::shortcuts::tests::lnk;
    use crate::safety::AuthorizedPath;

    #[derive(Default)]
    struct FakeTrash(Mutex<Vec<PathBuf>>);

    impl Disposer for FakeTrash {
        fn delete(&self, _: &AuthorizedPath) -> io::Result<()> {
            panic!("shortcuts must never be permanently deleted");
        }
        fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
            self.0.lock().unwrap().push(p.path().to_path_buf());
            fs::remove_file(p.path())
        }
    }

    struct Fx {
        dir: tempfile::TempDir,
        dirs: ShortcutDirs,
        audit: AuditLog,
        trash: FakeTrash,
    }

    fn fx() -> Fx {
        let dir = tempfile::tempdir().unwrap();
        let menu = dir.path().join("menu");
        fs::create_dir_all(menu.join("Startup")).unwrap();
        Fx {
            dirs: ShortcutDirs {
                removable: vec![menu.clone()],
                keep: vec![menu.join("Startup")],
            },
            audit: AuditLog::open(dir.path().join("audit.jsonl")).unwrap(),
            trash: FakeTrash::default(),
            dir,
        }
    }

    /// Writes a shortcut at `at` (relative to the fixture) pointing at `target`.
    fn shortcut(f: &Fx, at: &str, target: &str) -> PathBuf {
        let p = f.dir.path().join(at);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let t = f.dir.path().join(target).to_string_lossy().into_owned();
        fs::write(&p, lnk(&t, "", true, false)).unwrap();
        p
    }

    fn run(f: &Fx, paths: &[PathBuf], dry_run: bool) -> Vec<Outcome> {
        remove(
            paths,
            &f.dirs,
            &Policy::empty(),
            &f.trash,
            &f.audit,
            dry_run,
            &CancelToken::new(),
        )
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.outcome)
        .collect()
    }

    #[test]
    fn a_broken_shortcut_is_moved_to_the_trash_and_logged() {
        let f = fx();
        let p = shortcut(&f, "menu/old.lnk", "gone.exe");
        assert_eq!(run(&f, std::slice::from_ref(&p), false), [Outcome::Done]);
        assert!(!p.exists());
        assert_eq!(f.audit.read_all().unwrap().len(), 1);
    }

    #[test]
    fn a_dry_run_changes_and_logs_nothing() {
        let f = fx();
        let p = shortcut(&f, "menu/old.lnk", "gone.exe");
        assert_eq!(
            run(&f, std::slice::from_ref(&p), true),
            [Outcome::WouldClean]
        );
        assert!(p.exists());
        assert!(!f.audit.path().exists());
    }

    #[test]
    fn a_shortcut_that_works_again_is_left_alone() {
        let f = fx();
        let p = shortcut(&f, "menu/app.lnk", "app.exe");
        fs::write(f.dir.path().join("app.exe"), b"reinstalled").unwrap();
        let got = run(&f, std::slice::from_ref(&p), false);
        assert!(matches!(got[0], Outcome::NoLongerEligible { .. }));
        assert!(p.exists());
    }

    #[test]
    fn startup_entries_outside_folders_and_other_files_are_never_touched() {
        let f = fx();
        let startup = shortcut(&f, "menu/Startup/agent.lnk", "gone.exe");
        let outside = shortcut(&f, "elsewhere/x.lnk", "gone.exe");
        let other = f.dir.path().join("menu/notes.txt");
        fs::write(&other, b"keep me").unwrap();

        assert!(!f.dirs.allows(&startup) && !f.dirs.allows(&outside));
        let paths = [startup, outside, other];
        let got = run(&f, &paths, false);
        assert!(matches!(got[0], Outcome::RefusedBySafety { .. }));
        assert!(matches!(got[1], Outcome::RefusedBySafety { .. }));
        assert!(matches!(got[2], Outcome::NoLongerEligible { .. }));
        assert!(paths.iter().all(|p| p.exists()));
        assert!(f.trash.0.lock().unwrap().is_empty());
    }

    #[test]
    fn one_that_has_already_gone_is_reported() {
        let f = fx();
        let p = f.dir.path().join("menu/never.lnk");
        assert_eq!(run(&f, &[p], false), [Outcome::Gone]);
    }
}
