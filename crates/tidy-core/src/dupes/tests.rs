use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::*;
use crate::audit::{AuditLog, AuditOutcome};
use crate::clean::{Disposer, ExecError, ExecOptions};
use crate::plan::Outcome;
use crate::safety::AuthorizedPath;
use crate::scan::NullSink;
use crate::testutil::{dir_link, non_unicode_name};

/// Removes files for real (inside the fixture) and remembers what it was asked to trash.
#[derive(Default)]
struct Remover {
    trashed: Mutex<Vec<PathBuf>>,
}

impl Disposer for Remover {
    fn delete(&self, _: &AuthorizedPath) -> io::Result<()> {
        panic!("duplicates must never be permanently deleted");
    }
    fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
        self.trashed.lock().unwrap().push(p.path().to_path_buf());
        fs::remove_file(p.path())
    }
}

struct Fx {
    dir: tempfile::TempDir,
    root: PathBuf,
    audit: AuditLog,
}

fn fx() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path().join(".."))
        .map(|_| dir.path().join("data"))
        .unwrap();
    fs::create_dir_all(&root).unwrap();
    let audit = AuditLog::open(dir.path().join("audit.jsonl")).unwrap();
    Fx { dir, root, audit }
}

fn put(p: &Path, data: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}

fn opts(f: &Fx) -> DupeOptions {
    DupeOptions {
        min_size: 1,
        ..DupeOptions::new(vec![f.root.clone()])
    }
}

fn run(o: &DupeOptions) -> DupeResult {
    find(o, &Policy::empty(), &NullSink, &CancelToken::new()).unwrap()
}

fn names(g: &DupeGroup) -> Vec<String> {
    g.files
        .iter()
        .map(|f| f.path.0.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

fn live() -> ExecOptions {
    ExecOptions {
        dry_run: false,
        detect_in_use: false,
        ..Default::default()
    }
}

#[test]
fn identical_files_are_grouped() {
    let f = fx();
    put(&f.root.join("a.bin"), b"same content");
    put(&f.root.join("sub/b.bin"), b"same content");
    put(&f.root.join("c.bin"), b"other content");
    let r = run(&opts(&f));
    assert_eq!(r.groups.len(), 1);
    assert_eq!(names(&r.groups[0]), ["a.bin", "b.bin"]);
    assert_eq!(r.groups[0].bytes_each, 12);
    assert_eq!(r.reclaimable_bytes(), 12);
    assert_eq!(r.files_examined, 3);
}

#[test]
fn same_size_and_same_edges_but_different_middle_is_not_a_duplicate() {
    let f = fx();
    let n = 64 * 1024;
    let a = vec![1u8; n];
    let mut b = a.clone();
    b[n / 2] = 2;
    put(&f.root.join("a"), &a);
    put(&f.root.join("b"), &b);
    assert!(run(&opts(&f)).groups.is_empty());
}

#[test]
fn hard_links_are_not_duplicates() {
    let f = fx();
    put(&f.root.join("a"), b"shared storage");
    if fs::hard_link(f.root.join("a"), f.root.join("b")).is_err() {
        return;
    }
    let r = run(&opts(&f));
    assert!(r.groups.is_empty());
    assert_eq!(r.hardlinks_skipped, 1);
}

#[test]
fn links_are_not_followed() {
    let f = fx();
    let outside = f.dir.path().join("outside");
    put(&outside.join("x"), b"duplicate me");
    put(&f.root.join("x"), b"duplicate me");
    if !dir_link(&f.root.join("link"), &outside) {
        return;
    }
    assert!(run(&opts(&f)).groups.is_empty());
}

#[test]
fn min_size_ignore_and_skip_dirs_apply() {
    let f = fx();
    put(&f.root.join("a"), b"0123456789");
    put(&f.root.join("b"), b"0123456789");
    put(&f.root.join("skipme.tmp"), b"0123456789");
    put(&f.root.join("node_modules/x"), b"0123456789");

    let mut o = opts(&f);
    o.ignore = vec!["**/*.tmp".into()];
    let r = run(&o);
    assert_eq!(names(&r.groups[0]), ["a", "b"], "ignore glob and skip dir");

    o.min_size = 11;
    assert!(run(&o).groups.is_empty());

    // A skipped name only applies below the root, never to the root itself.
    let inside = f.root.join("node_modules");
    let o = DupeOptions {
        min_size: 1,
        ..DupeOptions::new(vec![inside])
    };
    put(&f.root.join("node_modules/y"), b"0123456789");
    assert_eq!(run(&o).groups.len(), 1);
}

#[test]
fn dot_folders_are_skipped_unless_chosen_or_asked_for() {
    let f = fx();
    put(&f.root.join(".expo/cache/app.apk"), b"same bytes");
    put(&f.root.join(".expo/store/e6"), b"same bytes");
    assert!(run(&opts(&f)).groups.is_empty());

    let chosen = DupeOptions {
        min_size: 1,
        ..DupeOptions::new(vec![f.root.join(".expo")])
    };
    assert_eq!(run(&chosen).groups.len(), 1, "a chosen folder is searched");

    let everything = DupeOptions {
        skip_dot_dirs: false,
        ..opts(&f)
    };
    assert_eq!(run(&everything).groups.len(), 1);
}

#[test]
fn ignored_file_types_are_matched_whatever_their_case() {
    let f = fx();
    for name in ["a.DLL", "b.dll", "c.bin", "d.bin"] {
        put(&f.root.join(name), b"same bytes");
    }
    let o = DupeOptions {
        ignore_extensions: vec!["dll".into()],
        ..opts(&f)
    };
    assert_eq!(names(&run(&o).groups[0]), ["c.bin", "d.bin"]);
}

#[test]
fn protected_trees_are_not_searched() {
    let f = fx();
    put(&f.root.join("a"), b"data data");
    put(&f.root.join("secret/b"), b"data data");
    let policy = Policy::empty().with_tree(f.root.join("secret"));
    let r = find(&opts(&f), &policy, &NullSink, &CancelToken::new()).unwrap();
    assert!(r.groups.is_empty());
    assert!(r.skipped_entries >= 1);
}

#[test]
fn bad_input_is_rejected() {
    let f = fx();
    let p = Policy::empty();
    let c = CancelToken::new();
    let none = DupeOptions::new(vec![]);
    assert!(matches!(
        find(&none, &p, &NullSink, &c),
        Err(DupeError::NoRoots)
    ));
    let missing = DupeOptions::new(vec![f.root.join("missing")]);
    assert!(matches!(
        find(&missing, &p, &NullSink, &c),
        Err(DupeError::BadRoot { .. })
    ));
    let prot = Policy::empty().with_tree(&f.root);
    assert!(matches!(
        find(&opts(&f), &prot, &NullSink, &c),
        Err(DupeError::BadRoot { .. })
    ));
    let mut bad = opts(&f);
    bad.ignore = vec!["[".into()];
    assert!(matches!(
        find(&bad, &p, &NullSink, &c),
        Err(DupeError::BadRoot { .. })
    ));
}

#[test]
fn nested_roots_do_not_double_count() {
    let f = fx();
    put(&f.root.join("a"), b"twin twin");
    put(&f.root.join("sub/b"), b"twin twin");
    let o = DupeOptions {
        min_size: 1,
        ..DupeOptions::new(vec![f.root.clone(), f.root.join("sub")])
    };
    let r = run(&o);
    assert_eq!(r.groups[0].files.len(), 2);
}

#[test]
fn cancellation_stops_the_search() {
    let f = fx();
    put(&f.root.join("a"), b"zzzz");
    put(&f.root.join("b"), b"zzzz");
    let c = CancelToken::new();
    c.cancel();
    assert!(matches!(
        find(&opts(&f), &Policy::empty(), &NullSink, &c),
        Err(DupeError::Cancelled)
    ));
}

#[test]
fn progress_reports_each_phase() {
    let f = fx();
    put(&f.root.join("a"), b"zzzz");
    put(&f.root.join("b"), b"zzzz");
    let phases = Mutex::new(Vec::<String>::new());
    let sink = |p: &Progress<'_>| phases.lock().unwrap().push(p.target_id.to_string());
    find(&opts(&f), &Policy::empty(), &sink, &CancelToken::new()).unwrap();
    let got = phases.into_inner().unwrap();
    for want in ["dupes:size", "dupes:partial", "dupes:full"] {
        assert!(got.iter().any(|p| p == want), "missing {want}");
    }
}

#[test]
fn groups_are_ordered_by_reclaimable_space() {
    let f = fx();
    for n in ["a", "b"] {
        put(&f.root.join(n), b"small");
    }
    for n in ["c", "d", "e"] {
        put(&f.root.join(n), &[7u8; 100]);
    }
    let r = run(&opts(&f));
    assert_eq!(r.groups[0].reclaimable_bytes(), 200);
    assert_eq!(r.groups[1].reclaimable_bytes(), 5);
    assert_eq!(r.reclaimable_bytes(), 205);
}

#[test]
fn json_round_trip_keeps_non_unicode_paths() {
    let f = fx();
    let odd = f.root.join(non_unicode_name());
    if fs::write(&odd, b"odd twin").is_err() {
        eprintln!("skipped: filesystem rejects non-Unicode names");
        return;
    }
    put(&f.root.join("plain"), b"odd twin");
    let r = run(&opts(&f));
    let back: DupeResult = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(back, r);
    assert!(back.groups[0].files.iter().any(|x| x.path.0 == odd));
}

fn group(files: &[(&str, Option<i64>)]) -> DupeGroup {
    DupeGroup {
        hash: "h".into(),
        bytes_each: 1,
        files: files
            .iter()
            .map(|(p, m)| DupeFile {
                path: PathBuf::from(p).into(),
                modified_unix: *m,
            })
            .collect(),
    }
}

#[test]
fn keep_strategies_and_tie_breaks() {
    let g = group(&[("/z/deep/a", Some(10)), ("/b", Some(30)), ("/c", Some(20))]);
    assert_eq!(suggest_keep(&g, KeepStrategy::Oldest), 0);
    assert_eq!(suggest_keep(&g, KeepStrategy::Newest), 1);
    assert_eq!(
        suggest_keep(&g, KeepStrategy::ShortestPath),
        1,
        "ties on length go to path order"
    );
    let t = group(&[("/b", Some(5)), ("/a", Some(5))]);
    assert_eq!(
        suggest_keep(&t, KeepStrategy::Oldest),
        1,
        "tie breaks on path"
    );
    let u = group(&[("/a", None), ("/b", Some(5))]);
    assert_eq!(
        suggest_keep(&u, KeepStrategy::Oldest),
        1,
        "unknown times lose"
    );
    assert_eq!(suggest_keep(&u, KeepStrategy::Newest), 1);
}

fn sample(f: &Fx) -> DupeResult {
    put(&f.root.join("a"), b"content one");
    put(&f.root.join("b"), b"content one");
    put(&f.root.join("c"), b"content one");
    run(&opts(f))
}

#[test]
fn selection_rules() {
    let f = fx();
    let r = sample(&f);
    let roots = [f.root.clone()];
    let p = plan_from_selection(&r, &roots, &[f.root.join("b"), f.root.join("c")]).unwrap();
    assert_eq!(p.groups[0].keep.len(), 1);
    assert_eq!(p.remove_count(), 2);
    assert_eq!(p.remove_bytes(), 22);

    let all = [f.root.join("a"), f.root.join("b"), f.root.join("c")];
    assert!(matches!(
        plan_from_selection(&r, &roots, &all),
        Err(PlanError::WouldRemoveAll(_))
    ));
    assert!(matches!(
        plan_from_selection(&r, &roots, &[f.root.join("nope")]),
        Err(PlanError::UnknownPath(_))
    ));
    let none = plan_from_selection(&r, &roots, &[]).unwrap();
    assert!(none.groups.is_empty());
}

#[test]
fn plan_validation() {
    let f = fx();
    let r = sample(&f);
    let good = plan_from_suggestion(
        &r,
        std::slice::from_ref(&f.root),
        KeepStrategy::ShortestPath,
    );
    good.validate().unwrap();
    assert_eq!(good.groups[0].keep[0].0, f.root.join("a"));

    let mut p = good.clone();
    p.version = 99;
    assert!(matches!(
        p.validate(),
        Err(PlanError::Version { found: 99 })
    ));
    let mut p = good.clone();
    p.roots.clear();
    assert_eq!(p.validate(), Err(PlanError::NoRoots));
    let mut p = good.clone();
    p.groups[0].keep.clear();
    assert_eq!(p.validate(), Err(PlanError::EmptyKeep));
    let mut p = good.clone();
    p.groups[0].remove.clear();
    assert_eq!(p.validate(), Err(PlanError::EmptyRemove));
    let mut p = good.clone();
    let k = p.groups[0].keep[0].clone();
    p.groups[0].remove.push(k);
    assert!(matches!(p.validate(), Err(PlanError::Overlap(_))));
    let mut p = good.clone();
    let dup = p.groups[0].remove[0].clone();
    p.groups[0].remove.push(dup);
    assert!(matches!(p.validate(), Err(PlanError::DuplicatePath(_))));
}

fn exec(f: &Fx, plan: &DupePlan, o: ExecOptions, d: &Remover) -> Result<CleanReport, ExecError> {
    let policy = Policy::empty();
    DupeExecutor::new(&policy, d, &f.audit).with_options(o).run(
        plan,
        &NullSink,
        &CancelToken::new(),
    )
}

use crate::plan::CleanReport;

fn plan_of(f: &Fx, r: &DupeResult) -> DupePlan {
    plan_from_suggestion(r, std::slice::from_ref(&f.root), KeepStrategy::ShortestPath)
}

#[test]
fn dry_run_changes_and_audits_nothing() {
    let f = fx();
    let r = sample(&f);
    let d = Remover::default();
    let rep = exec(&f, &plan_of(&f, &r), ExecOptions::default(), &d).unwrap();
    assert!(rep.dry_run);
    assert!(rep.items.iter().all(|i| i.outcome == Outcome::WouldClean));
    assert_eq!(rep.would_free_bytes(), 22);
    assert!(d.trashed.lock().unwrap().is_empty());
    assert!(f.root.join("b").exists());
    assert!(!f.audit.path().exists());
}

#[test]
fn real_run_trashes_duplicates_keeps_one_and_audits() {
    let f = fx();
    let r = sample(&f);
    let d = Remover::default();
    let rep = exec(&f, &plan_of(&f, &r), live(), &d).unwrap();
    assert_eq!(rep.freed_bytes(), 22);
    assert!(f.root.join("a").exists());
    assert!(!f.root.join("b").exists() && !f.root.join("c").exists());
    let log = f.audit.read_all().unwrap();
    assert_eq!(log.len(), 2);
    assert!(log.iter().all(|l| l.outcome == AuditOutcome::Done));
}

#[test]
fn changed_content_is_not_removed() {
    let f = fx();
    let r = sample(&f);
    put(&f.root.join("b"), b"content two");
    let d = Remover::default();
    let rep = exec(&f, &plan_of(&f, &r), live(), &d).unwrap();
    assert!(f.root.join("b").exists(), "edited file survives");
    assert!(!f.root.join("c").exists());
    assert!(rep
        .items
        .iter()
        .any(|i| matches!(i.outcome, Outcome::NoLongerEligible { .. })));
}

#[test]
fn a_modified_or_missing_keep_blocks_every_removal() {
    for modify in [true, false] {
        let f = fx();
        let r = sample(&f);
        if modify {
            put(&f.root.join("a"), b"content two");
        } else {
            fs::remove_file(f.root.join("a")).unwrap();
        }
        let d = Remover::default();
        let rep = exec(&f, &plan_of(&f, &r), live(), &d).unwrap();
        assert!(f.root.join("b").exists() && f.root.join("c").exists());
        assert!(d.trashed.lock().unwrap().is_empty());
        assert_eq!(rep.done_count(), 0);
    }
}

#[test]
fn files_outside_the_roots_are_refused() {
    let f = fx();
    let r = sample(&f);
    let other = f.dir.path().join("other");
    put(&other.join("x"), b"content one");
    let mut p = plan_of(&f, &r);
    p.groups[0].remove.push(other.join("x").into());
    let d = Remover::default();
    let rep = exec(&f, &p, live(), &d).unwrap();
    assert!(other.join("x").exists());
    assert!(rep
        .items
        .iter()
        .any(|i| matches!(i.outcome, Outcome::RefusedBySafety { .. })));
}

#[test]
fn hard_link_to_the_kept_copy_is_not_removed() {
    let f = fx();
    let r = sample(&f);
    let p = plan_of(&f, &r);
    fs::remove_file(f.root.join("b")).unwrap();
    if fs::hard_link(f.root.join("a"), f.root.join("b")).is_err() {
        return;
    }
    let d = Remover::default();
    exec(&f, &p, live(), &d).unwrap();
    assert!(
        f.root.join("b").exists(),
        "removing a hard link frees nothing"
    );
}

#[test]
fn invalid_plans_are_rejected_before_anything_happens() {
    let f = fx();
    let r = sample(&f);
    let mut p = plan_of(&f, &r);
    p.groups[0].keep.clear();
    let d = Remover::default();
    assert!(matches!(
        exec(&f, &p, live(), &d),
        Err(ExecError::InvalidPlan(_))
    ));
    assert!(f.root.join("b").exists());
}

#[test]
fn cancellation_and_audit_failure_stop_the_run() {
    let f = fx();
    let r = sample(&f);
    let p = plan_of(&f, &r);
    let c = CancelToken::new();
    c.cancel();
    let policy = Policy::empty();
    let d = Remover::default();
    let rep = DupeExecutor::new(&policy, &d, &f.audit)
        .with_options(live())
        .run(&p, &NullSink, &c)
        .unwrap();
    assert!(rep.cancelled && rep.items.is_empty());

    // An audit log that cannot be written stops the run after the first removal.
    let blocker = f.dir.path().join("blocker");
    fs::write(&blocker, b"x").unwrap();
    let bad = AuditLog::open(blocker.join("audit.jsonl")).unwrap();
    let err = DupeExecutor::new(&policy, &d, &bad)
        .with_options(live())
        .run(&p, &NullSink, &CancelToken::new())
        .unwrap_err();
    match err {
        ExecError::Audit { report, .. } => assert_eq!(report.items.len(), 1),
        other => panic!("unexpected {other}"),
    }
}

#[test]
fn end_to_end_find_plan_json_execute() {
    let f = fx();
    for n in ["one/a.dat", "two/b.dat", "three/c.dat"] {
        put(&f.root.join(n), &vec![9u8; 50_000]);
    }
    put(&f.root.join("unique.dat"), &vec![8u8; 50_000]);
    let r = run(&opts(&f));
    let plan = plan_from_suggestion(
        &r,
        std::slice::from_ref(&f.root),
        KeepStrategy::ShortestPath,
    );
    let json = serde_json::to_string(&plan).unwrap();
    let plan: DupePlan = serde_json::from_str(&json).unwrap();
    let d = Remover::default();
    let rep = exec(&f, &plan, live(), &d).unwrap();
    assert_eq!(rep.freed_bytes(), 100_000);
    let left = ["one/a.dat", "two/b.dat", "three/c.dat"]
        .iter()
        .filter(|n| f.root.join(n).exists())
        .count();
    assert_eq!(left, 1);
    assert!(f.root.join("unique.dat").exists());
    assert!(run(&opts(&f)).groups.is_empty(), "nothing left to find");
}

#[test]
#[ignore = "benchmark: run with --ignored --nocapture"]
fn large_tree_benchmark() {
    let f = fx();
    for i in 0..3000 {
        put(
            &f.root.join(format!("d{}/f{i}", i % 50)),
            &vec![(i % 40) as u8; 20_000],
        );
    }
    let t = std::time::Instant::now();
    let r = run(&opts(&f));
    println!("{} groups in {:?}", r.groups.len(), t.elapsed());
}

#[test]
fn folders_inside_a_git_repository_are_skipped_unless_chosen_or_asked_for() {
    let f = fx();
    // Like `git/Quarkus`: the repository folder holds two projects with the same jar.
    put(&f.root.join("repo/.git/HEAD"), b"ref");
    put(&f.root.join("repo/a/target/lib/x.jar"), b"same bytes");
    put(&f.root.join("repo/b/target/lib/x.jar"), b"same bytes");
    assert!(run(&opts(&f)).groups.is_empty());

    let chosen = DupeOptions {
        min_size: 1,
        ..DupeOptions::new(vec![f.root.join("repo")])
    };
    assert_eq!(run(&chosen).groups.len(), 1, "a chosen folder is searched");

    let everything = DupeOptions {
        skip_repositories: false,
        ..opts(&f)
    };
    assert_eq!(run(&everything).groups.len(), 1);
}
