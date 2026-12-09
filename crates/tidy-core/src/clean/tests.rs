use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use tempfile::TempDir;

use super::*;
use crate::plan::{CleanPlan, Risk, ScanResult};
use crate::scan::{scan, NullSink, ScanOptions};
use crate::testutil::{age_dir, age_file, dir_link, write_file};

const DAY: Duration = Duration::from_secs(86_400);

struct Fx {
    _tmp: TempDir,
    base: PathBuf,
    root: PathBuf,
    audit: AuditLog,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("root");
    fs::create_dir_all(&root).unwrap();
    let audit = AuditLog::open(base.join("audit/audit.jsonl")).unwrap();
    Fx {
        _tmp: tmp,
        base,
        root,
        audit,
    }
}

fn target(root: &Path, mode: DeleteMode) -> Target {
    Target::new("t", "Test", "desc", Risk::Safe, mode).with_roots([root.to_path_buf()])
}

fn item(path: &Path, bytes: u64) -> PlanItem {
    PlanItem {
        target_id: "t".into(),
        path: path.to_path_buf(),
        bytes,
    }
}

fn plan(items: Vec<PlanItem>) -> CleanPlan {
    CleanPlan {
        version: PLAN_VERSION,
        items,
    }
}

fn live() -> ExecOptions {
    ExecOptions {
        dry_run: false,
        ..Default::default()
    }
}

/// Records what it is asked to do instead of doing it, so tests never touch the real Trash.
#[derive(Default)]
struct Recorder {
    deleted: Mutex<Vec<PathBuf>>,
    trashed: Mutex<Vec<PathBuf>>,
    fail_with: Mutex<Option<io::ErrorKind>>,
    lock_error: bool,
}

impl Disposer for Recorder {
    fn delete(&self, p: &AuthorizedPath) -> io::Result<()> {
        self.fail()?;
        self.deleted.lock().unwrap().push(p.path().to_path_buf());
        Ok(())
    }

    fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
        self.fail()?;
        self.trashed.lock().unwrap().push(p.path().to_path_buf());
        Ok(())
    }
}

impl Recorder {
    fn fail(&self) -> io::Result<()> {
        if self.lock_error {
            #[cfg(windows)]
            return Err(io::Error::from_raw_os_error(32));
            #[cfg(unix)]
            return Err(io::Error::from_raw_os_error(26));
        }
        match *self.fail_with.lock().unwrap() {
            Some(kind) => Err(io::Error::new(kind, "injected failure")),
            None => Ok(()),
        }
    }
}

fn run_with(
    f: &Fx,
    t: &Target,
    disposer: &dyn Disposer,
    options: ExecOptions,
    p: &CleanPlan,
) -> Result<CleanReport, ExecError> {
    let policy = Policy::empty();
    let targets = std::slice::from_ref(t);
    Executor::new(targets, &policy, disposer, &f.audit)
        .with_options(options)
        .run(p, &NullSink, &CancelToken::new())
}

fn outcome(r: &CleanReport, n: usize) -> &Outcome {
    &r.items[n].outcome
}

// ---------- dry run ----------

#[test]
fn dry_run_is_the_default_and_changes_nothing() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 10);
    let t = target(&f.root, DeleteMode::PermanentCache);
    assert!(ExecOptions::default().dry_run);
    let rec = Recorder::default();
    let r = run_with(
        &f,
        &t,
        &rec,
        ExecOptions::default(),
        &plan(vec![item(&f.root.join("a.bin"), 10)]),
    )
    .unwrap();
    assert!(r.dry_run);
    assert_eq!(outcome(&r, 0), &Outcome::WouldClean);
    assert_eq!(r.would_free_bytes(), 10);
    assert_eq!(r.freed_bytes(), 0);
    assert!(f.root.join("a.bin").exists());
    assert!(rec.deleted.lock().unwrap().is_empty());
    assert!(
        f.audit.read_all().unwrap().is_empty(),
        "dry runs are not audited"
    );
}

// ---------- real removal ----------

#[test]
fn deletes_files_and_directories_for_real_inside_a_temp_fixture() {
    let f = fx();
    write_file(&f.root.join("dir/a.bin"), 10);
    write_file(&f.root.join("dir/sub/b.bin"), 20);
    write_file(&f.root.join("loose.bin"), 5);
    write_file(&f.root.join("keep.bin"), 99);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let p = plan(vec![
        item(&f.root.join("dir"), 30),
        item(&f.root.join("loose.bin"), 5),
    ]);
    let r = run_with(&f, &t, &OsDisposer, live(), &p).unwrap();
    assert_eq!(r.done_count(), 2);
    assert_eq!(r.freed_bytes(), 35);
    assert!(!f.root.join("dir").exists());
    assert!(!f.root.join("loose.bin").exists());
    assert!(
        f.root.join("keep.bin").exists(),
        "unplanned files are untouched"
    );
    assert!(f.root.exists(), "the root itself is never removed");
}

#[test]
fn trash_mode_uses_trash_and_cache_mode_uses_delete() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let p = plan(vec![item(&f.root.join("a.bin"), 1)]);

    let rec = Recorder::default();
    run_with(&f, &target(&f.root, DeleteMode::Trash), &rec, live(), &p).unwrap();
    assert_eq!(rec.trashed.lock().unwrap().len(), 1);
    assert!(rec.deleted.lock().unwrap().is_empty());

    let rec = Recorder::default();
    run_with(
        &f,
        &target(&f.root, DeleteMode::PermanentCache),
        &rec,
        live(),
        &p,
    )
    .unwrap();
    assert_eq!(rec.deleted.lock().unwrap().len(), 1);
    assert!(rec.trashed.lock().unwrap().is_empty());
}

#[test]
fn the_disposer_receives_the_resolved_authorized_path() {
    let f = fx();
    write_file(&f.root.join("a/b.bin"), 1);
    let rec = Recorder::default();
    run_with(
        &f,
        &target(&f.root, DeleteMode::Trash),
        &rec,
        live(),
        &plan(vec![item(&f.root.join("a/b.bin"), 1)]),
    )
    .unwrap();
    let got = rec.trashed.lock().unwrap()[0].clone();
    assert_eq!(got, fs::canonicalize(f.root.join("a/b.bin")).unwrap());
}

#[cfg(windows)]
#[test]
fn read_only_files_are_removed_on_windows() {
    let f = fx();
    let file = f.root.join("ro.bin");
    write_file(&file, 4);
    let mut perms = fs::metadata(&file).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&file, perms).unwrap();
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(&f, &t, &OsDisposer, live(), &plan(vec![item(&file, 4)])).unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::Done);
    assert!(!file.exists());
}

// ---------- plan files are candidates, never permissions ----------

#[test]
fn refuses_unknown_and_elevated_targets() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let mut bad = item(&f.root.join("a.bin"), 1);
    bad.target_id = "no.such.target".into();
    let r = run_with(&f, &t, &Recorder::default(), live(), &plan(vec![bad])).unwrap();
    assert!(
        matches!(outcome(&r, 0), Outcome::RefusedBySafety { reason } if reason.contains("unknown target"))
    );

    let elevated = target(&f.root, DeleteMode::PermanentCache).needs_elevation();
    let r = run_with(
        &f,
        &elevated,
        &Recorder::default(),
        live(),
        &plan(vec![item(&f.root.join("a.bin"), 1)]),
    )
    .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::RefusedBySafety { .. }));
    assert!(f.root.join("a.bin").exists());
}

#[test]
fn refuses_paths_outside_the_root_the_root_itself_and_relative_and_dotdot_paths() {
    let f = fx();
    let outside = f.base.join("outside");
    write_file(&outside.join("secret.bin"), 9);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let dotdot = PathBuf::from(format!(
        "{}{}..{}outside{}secret.bin",
        f.root.display(),
        std::path::MAIN_SEPARATOR,
        std::path::MAIN_SEPARATOR,
        std::path::MAIN_SEPARATOR
    ));
    let p = plan(vec![
        item(&outside.join("secret.bin"), 9),
        item(&f.root, 0),
        item(Path::new("relative/path.bin"), 1),
        item(&dotdot, 9),
    ]);
    let rec = Recorder::default();
    let r = run_with(&f, &t, &rec, live(), &p).unwrap();
    for n in 0..4 {
        assert!(
            matches!(outcome(&r, n), Outcome::RefusedBySafety { .. }),
            "item {n}: {:?}",
            outcome(&r, n)
        );
    }
    assert!(rec.deleted.lock().unwrap().is_empty());
    assert!(outside.join("secret.bin").exists());
}

#[test]
fn refuses_protected_paths_even_inside_the_root() {
    let f = fx();
    write_file(&f.root.join("precious/a.bin"), 1);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::empty().with_tree(f.root.join("precious"));
    let rec = Recorder::default();
    let r = Executor::new(std::slice::from_ref(&t), &policy, &rec, &f.audit)
        .with_options(live())
        .run(
            &plan(vec![item(&f.root.join("precious/a.bin"), 1)]),
            &NullSink,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::RefusedBySafety { .. }));
    assert!(f.root.join("precious/a.bin").exists());
}

#[test]
fn a_target_whose_roots_are_all_unusable_refuses_everything() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::empty().with_tree(&f.root); // root is itself protected
    let rec = Recorder::default();
    let r = Executor::new(std::slice::from_ref(&t), &policy, &rec, &f.audit)
        .with_options(live())
        .run(
            &plan(vec![item(&f.root.join("a.bin"), 1)]),
            &NullSink,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::RefusedBySafety { .. }));
    assert!(rec.deleted.lock().unwrap().is_empty());
}

#[test]
fn tampered_plan_cannot_delete_files_that_are_too_new() {
    let f = fx();
    write_file(&f.root.join("new.bin"), 7);
    let t = target(&f.root, DeleteMode::PermanentCache).with_min_age(DAY);
    let rec = Recorder::default();
    let r = run_with(
        &f,
        &t,
        &rec,
        live(),
        &plan(vec![item(&f.root.join("new.bin"), 7)]),
    )
    .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::NoLongerEligible { .. }));
    assert!(rec.deleted.lock().unwrap().is_empty());
    assert!(f.root.join("new.bin").exists());
}

#[test]
fn tampered_plan_cannot_delete_files_that_do_not_match_the_filter() {
    let f = fx();
    write_file(&f.root.join("thumbcache_1.db"), 3);
    write_file(&f.root.join("settings.ini"), 3);
    let t = target(&f.root, DeleteMode::PermanentCache)
        .with_filter(crate::targets::Filter::only(["thumbcache_*.db"]));
    let p = plan(vec![
        item(&f.root.join("settings.ini"), 3),
        item(&f.root.join("thumbcache_1.db"), 3),
    ]);
    let r = run_with(&f, &t, &OsDisposer, live(), &p).unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::NoLongerEligible { .. }));
    assert_eq!(outcome(&r, 1), &Outcome::Done);
    assert!(f.root.join("settings.ini").exists());
    assert!(!f.root.join("thumbcache_1.db").exists());
}

#[test]
fn a_directory_with_one_young_file_is_not_removed_at_all() {
    let f = fx();
    write_file(&f.root.join("dir/old.bin"), 1);
    write_file(&f.root.join("dir/new.bin"), 1);
    age_file(&f.root.join("dir/old.bin"), 5 * DAY);
    age_dir(&f.root.join("dir"), 5 * DAY);
    let t = target(&f.root, DeleteMode::PermanentCache).with_min_age(DAY);
    let r = run_with(
        &f,
        &t,
        &OsDisposer,
        live(),
        &plan(vec![item(&f.root.join("dir"), 2)]),
    )
    .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::NoLongerEligible { .. }));
    assert!(f.root.join("dir/old.bin").exists() && f.root.join("dir/new.bin").exists());
}

#[test]
fn tampered_plan_cannot_reach_into_excluded_folders() {
    let f = fx();
    write_file(&f.root.join("browser/data.bin"), 5);
    let t = target(&f.root, DeleteMode::PermanentCache).with_excludes([f.root.join("browser")]);
    let p = plan(vec![
        item(&f.root.join("browser"), 5),
        item(&f.root.join("browser/data.bin"), 5),
    ]);
    let r = run_with(&f, &t, &OsDisposer, live(), &p).unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::NoLongerEligible { .. }));
    assert!(matches!(outcome(&r, 1), Outcome::NoLongerEligible { .. }));
    assert!(f.root.join("browser/data.bin").exists());
}

#[test]
fn a_link_inside_a_directory_blocks_it_and_the_link_target_survives() {
    let f = fx();
    let outside = f.base.join("outside");
    write_file(&outside.join("secret.bin"), 9);
    write_file(&f.root.join("d/a.bin"), 1);
    if !dir_link(&f.root.join("d/link"), &outside) {
        eprintln!("skipped: cannot create directory links here");
        return;
    }
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(
        &f,
        &t,
        &OsDisposer,
        live(),
        &plan(vec![item(&f.root.join("d"), 1)]),
    )
    .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::NoLongerEligible { .. }));
    assert!(outside.join("secret.bin").exists());
    assert!(f.root.join("d/a.bin").exists());
}

#[test]
fn a_link_as_the_item_itself_is_refused() {
    let f = fx();
    let outside = f.base.join("outside");
    write_file(&outside.join("secret.bin"), 9);
    let link = f.root.join("link");
    if !dir_link(&link, &outside) {
        eprintln!("skipped: cannot create directory links here");
        return;
    }
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(&f, &t, &OsDisposer, live(), &plan(vec![item(&link, 9)])).unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::RefusedBySafety { .. }));
    assert!(outside.join("secret.bin").exists());
}

#[test]
fn execution_uses_the_current_age_policy_not_the_one_the_scan_used() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 3);
    let t = target(&f.root, DeleteMode::PermanentCache).with_min_age(DAY);
    // Scan with "no minimum age", then execute with the target's own 1-day default.
    let scanned: ScanResult = scan(
        std::slice::from_ref(&t),
        &Policy::empty(),
        &ScanOptions {
            ages: AgePolicy {
                all: Some(Duration::ZERO),
                ..Default::default()
            },
            ..Default::default()
        },
        &NullSink,
        &CancelToken::new(),
    )
    .unwrap();
    let p = CleanPlan::default_selection(&scanned);
    assert_eq!(p.items.len(), 1);
    let r = run_with(&f, &t, &OsDisposer, live(), &p).unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::NoLongerEligible { .. }));
    assert!(f.root.join("a.bin").exists());

    // Same plan, same explicit ages: it goes through.
    let opts = ExecOptions {
        dry_run: false,
        ages: AgePolicy {
            all: Some(Duration::ZERO),
            ..Default::default()
        },
        ..Default::default()
    };
    let r = run_with(&f, &t, &OsDisposer, opts, &p).unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::Done);
}

// ---------- in use, vanished, failures ----------

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn files_held_open_are_skipped_not_forced() {
    let f = fx();
    write_file(&f.root.join("busy.bin"), 5);
    let _held = fs::File::open(f.root.join("busy.bin")).unwrap();
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(
        &f,
        &t,
        &OsDisposer,
        live(),
        &plan(vec![item(&f.root.join("busy.bin"), 5)]),
    )
    .unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::SkippedInUse);
    assert!(f.root.join("busy.bin").exists());
    assert_eq!(r.freed_bytes(), 0);
}

#[test]
fn an_os_lock_error_during_removal_is_reported_as_in_use() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 5);
    let rec = Recorder {
        lock_error: true,
        ..Default::default()
    };
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(
        &f,
        &t,
        &rec,
        live(),
        &plan(vec![item(&f.root.join("a.bin"), 5)]),
    )
    .unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::SkippedInUse);
}

#[test]
fn other_removal_errors_are_reported_with_their_message_and_the_run_continues() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 5);
    write_file(&f.root.join("b.bin"), 5);
    let rec = Recorder::default();
    *rec.fail_with.lock().unwrap() = Some(io::ErrorKind::PermissionDenied);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let p = plan(vec![
        item(&f.root.join("a.bin"), 5),
        item(&f.root.join("b.bin"), 5),
    ]);
    let r = run_with(&f, &t, &rec, live(), &p).unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::Error { message } if message.contains("injected")));
    assert!(matches!(outcome(&r, 1), Outcome::Error { .. }));
    assert_eq!(r.freed_bytes(), 0);
    assert_eq!(r.skipped_count(), 2);
}

#[test]
fn a_file_that_vanished_is_reported_as_gone() {
    let f = fx();
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(
        &f,
        &t,
        &Recorder::default(),
        live(),
        &plan(vec![item(&f.root.join("never-existed.bin"), 5)]),
    )
    .unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::Gone);
}

#[test]
fn removing_the_same_item_twice_is_harmless() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 5);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let p = plan(vec![
        item(&f.root.join("a.bin"), 5),
        item(&f.root.join("a.bin"), 5),
    ]);
    let r = run_with(&f, &t, &OsDisposer, live(), &p).unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::Done);
    assert_eq!(outcome(&r, 1), &Outcome::Gone);
    assert_eq!(r.freed_bytes(), 5);
}

#[test]
fn partial_removal_reports_only_what_was_actually_freed() {
    // A disposer that removes one of two files in a directory, then fails.
    struct Partial;
    impl Disposer for Partial {
        fn delete(&self, p: &AuthorizedPath) -> io::Result<()> {
            fs::remove_file(p.path().join("first.bin"))?;
            Err(io::Error::other("second file is locked"))
        }
        fn trash(&self, _: &AuthorizedPath) -> io::Result<()> {
            unreachable!()
        }
    }
    let f = fx();
    write_file(&f.root.join("dir/first.bin"), 30);
    write_file(&f.root.join("dir/second.bin"), 70);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let r = run_with(
        &f,
        &t,
        &Partial,
        live(),
        &plan(vec![item(&f.root.join("dir"), 100)]),
    )
    .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::Error { .. }));
    assert_eq!(r.items[0].bytes, 100);
    assert_eq!(r.freed_bytes(), 30);
}

// ---------- audit ----------

#[test]
fn every_outcome_is_audited_with_action_mode_and_path() {
    let f = fx();
    write_file(&f.root.join("done.bin"), 5);
    let outside = f.base.join("outside.bin");
    write_file(&outside, 1);
    let t = target(&f.root, DeleteMode::Trash);
    let p = plan(vec![
        item(&f.root.join("done.bin"), 5),
        item(&outside, 1),
        item(&f.root.join("gone.bin"), 1),
    ]);
    run_with(&f, &t, &Recorder::default(), live(), &p).unwrap();
    let log = f.audit.read_all().unwrap();
    assert_eq!(log.len(), 3);
    assert_eq!(log[0].action, AuditAction::Trash);
    assert_eq!(log[0].outcome, AuditOutcome::Done);
    assert_eq!(log[0].mode, Some(DeleteMode::Trash));
    assert!(log[0].path.ends_with("done.bin"));
    assert_eq!(log[1].outcome, AuditOutcome::Refused);
    assert!(log[1].error.is_some());
    assert_eq!(log[2].outcome, AuditOutcome::Skipped);
}

#[test]
fn a_failing_audit_log_stops_the_run_after_the_first_item() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    write_file(&f.root.join("b.bin"), 1);
    // A directory where the log file should be: every append fails.
    let bad_path = f.base.join("not-a-file");
    fs::create_dir_all(&bad_path).unwrap();
    let bad = AuditLog::open(&bad_path).unwrap();
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::empty();
    let err = Executor::new(std::slice::from_ref(&t), &policy, &OsDisposer, &bad)
        .with_options(live())
        .run(
            &plan(vec![
                item(&f.root.join("a.bin"), 1),
                item(&f.root.join("b.bin"), 1),
            ]),
            &NullSink,
            &CancelToken::new(),
        )
        .unwrap_err();
    match err {
        ExecError::Audit { report, .. } => assert_eq!(report.items.len(), 1),
        other => panic!("expected an audit error, got {other:?}"),
    }
    assert!(
        f.root.join("b.bin").exists(),
        "nothing runs unlogged after a log failure"
    );
}

// ---------- plan version, cancellation, progress, end to end ----------

#[test]
fn an_unsupported_plan_version_is_rejected_before_anything_happens() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let mut p = plan(vec![item(&f.root.join("a.bin"), 1)]);
    p.version = PLAN_VERSION + 1;
    let err = run_with(&f, &t, &OsDisposer, live(), &p).unwrap_err();
    assert!(matches!(err, ExecError::PlanVersion { .. }));
    assert!(f.root.join("a.bin").exists());
}

#[test]
fn a_cancelled_token_stops_before_any_item() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::empty();
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = Executor::new(std::slice::from_ref(&t), &policy, &OsDisposer, &f.audit)
        .with_options(live())
        .run(
            &plan(vec![item(&f.root.join("a.bin"), 1)]),
            &NullSink,
            &cancel,
        )
        .unwrap();
    assert!(r.cancelled);
    assert!(r.items.is_empty());
    assert!(f.root.join("a.bin").exists());
}

#[test]
fn cancelling_mid_run_keeps_what_was_done_and_stops() {
    let f = fx();
    for n in ["a", "b", "c"] {
        write_file(&f.root.join(format!("{n}.bin")), 2);
    }
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::empty();
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let sink = move |p: &Progress<'_>| {
        if p.files_seen == 1 {
            c2.cancel();
        }
    };
    let p = plan(
        ["a", "b", "c"]
            .iter()
            .map(|n| item(&f.root.join(format!("{n}.bin")), 2))
            .collect(),
    );
    let r = Executor::new(std::slice::from_ref(&t), &policy, &OsDisposer, &f.audit)
        .with_options(live())
        .run(&p, &sink, &cancel)
        .unwrap();
    assert!(r.cancelled);
    assert_eq!(r.items.len(), 1);
    assert!(!f.root.join("a.bin").exists());
    assert!(f.root.join("b.bin").exists() && f.root.join("c.bin").exists());
}

#[test]
fn progress_reports_items_processed_and_bytes_freed() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let f = fx();
    write_file(&f.root.join("a.bin"), 10);
    write_file(&f.root.join("b.bin"), 20);
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::empty();
    let last_items = AtomicU64::new(0);
    let last_bytes = AtomicU64::new(0);
    let sink = |p: &Progress<'_>| {
        last_items.store(p.files_seen, Ordering::Relaxed);
        last_bytes.store(p.bytes_found, Ordering::Relaxed);
    };
    let p = plan(vec![
        item(&f.root.join("a.bin"), 10),
        item(&f.root.join("b.bin"), 20),
    ]);
    Executor::new(std::slice::from_ref(&t), &policy, &OsDisposer, &f.audit)
        .with_options(live())
        .run(&p, &sink, &CancelToken::new())
        .unwrap();
    assert_eq!(last_items.load(Ordering::Relaxed), 2);
    assert_eq!(last_bytes.load(Ordering::Relaxed), 30);
}

#[test]
fn scan_then_default_plan_then_execute_removes_only_safe_items() {
    let f = fx();
    let safe_root = f.base.join("safe");
    let review_root = f.base.join("review");
    write_file(&safe_root.join("junk/a.bin"), 10);
    write_file(&review_root.join("maybe/b.bin"), 20);
    let safe = Target::new("safe", "Safe", "d", Risk::Safe, DeleteMode::PermanentCache)
        .with_roots([safe_root.clone()]);
    let review = Target::new(
        "review",
        "Review",
        "d",
        Risk::Review,
        DeleteMode::PermanentCache,
    )
    .with_roots([review_root.clone()]);
    let targets = vec![safe, review];
    let policy = Policy::empty();
    let scanned = scan(
        &targets,
        &policy,
        &ScanOptions::default(),
        &NullSink,
        &CancelToken::new(),
    )
    .unwrap();
    let p = CleanPlan::default_selection(&scanned);
    assert_eq!(p.items.len(), 1);

    // Plans survive a JSON round trip before execution, as they do on the CLI.
    let p: CleanPlan = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
    let r = Executor::new(&targets, &policy, &OsDisposer, &f.audit)
        .with_options(live())
        .run(&p, &NullSink, &CancelToken::new())
        .unwrap();
    assert_eq!(r.freed_bytes(), 10);
    assert!(!safe_root.join("junk").exists());
    assert!(
        review_root.join("maybe/b.bin").exists(),
        "Review items are not pre-selected"
    );
    assert!(safe_root.exists(), "roots survive");
}

#[test]
fn the_default_policy_would_never_let_a_fixture_outside_a_target_be_touched() {
    // The built-in policy still protects the home directory itself: a plan naming it is refused.
    let f = fx();
    let Some(home) = dirs::home_dir() else { return };
    let t = target(&f.root, DeleteMode::PermanentCache);
    let policy = Policy::for_current_os();
    let rec = Recorder::default();
    let r = Executor::new(std::slice::from_ref(&t), &policy, &rec, &f.audit)
        .with_options(live())
        .run(&plan(vec![item(&home, 0)]), &NullSink, &CancelToken::new())
        .unwrap();
    assert!(matches!(outcome(&r, 0), Outcome::RefusedBySafety { .. }));
    assert!(rec.deleted.lock().unwrap().is_empty() && rec.trashed.lock().unwrap().is_empty());
}

/// Moves a file into the *real* Recycle Bin / Trash, so it is skipped unless asked for:
/// `cargo test -- --ignored os_trash`.
#[test]
#[ignore = "touches the real Trash"]
fn os_trash_moves_a_fixture_file_to_the_real_trash() {
    let f = fx();
    write_file(&f.root.join("tidy-test-trash-me.bin"), 3);
    let t = target(&f.root, DeleteMode::Trash);
    let r = run_with(
        &f,
        &t,
        &OsDisposer,
        live(),
        &plan(vec![item(&f.root.join("tidy-test-trash-me.bin"), 3)]),
    )
    .unwrap();
    assert_eq!(outcome(&r, 0), &Outcome::Done);
    assert!(!f.root.join("tidy-test-trash-me.bin").exists());
}
