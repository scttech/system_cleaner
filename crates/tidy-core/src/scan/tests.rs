use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

use super::*;
use crate::plan::{DeleteMode, Risk};
use crate::targets::{Filter, Target};
use crate::testutil::{age_dir, age_file, dir_link, non_unicode_name, write_file};

const DAY: Duration = Duration::from_secs(86_400);

struct Fx {
    _tmp: TempDir,
    root: PathBuf,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("root");
    fs::create_dir_all(&root).unwrap();
    Fx { _tmp: tmp, root }
}

fn target(root: &Path) -> Target {
    Target::new("t", "Test", "desc", Risk::Safe, DeleteMode::PermanentCache)
        .with_roots([root.to_path_buf()])
}

fn run(t: &Target, policy: &Policy) -> ScanResult {
    scan(
        std::slice::from_ref(t),
        policy,
        &ScanOptions::default(),
        &NullSink,
        &CancelToken::new(),
    )
    .unwrap()
}

fn names(cat: &ScanCategory, root: &Path) -> Vec<String> {
    cat.items
        .iter()
        .map(|i| {
            i.path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect()
}

#[test]
fn sums_sizes_and_rolls_full_directories_into_one_item() {
    let f = fx();
    write_file(&f.root.join("dir1/a.bin"), 100);
    write_file(&f.root.join("dir1/sub/b.bin"), 50);
    write_file(&f.root.join("loose.bin"), 7);
    let r = run(&target(&f.root), &Policy::empty());
    let cat = &r.categories[0];
    assert_eq!(names(cat, &f.root), ["dir1", "loose.bin"]);
    assert_eq!(cat.total_bytes(), 157);
    assert_eq!(r.total_bytes(), 157);
    assert_eq!(cat.refused_items, 0);
}

#[test]
fn empty_folders_and_empty_roots_report_nothing() {
    let f = fx();
    fs::create_dir_all(f.root.join("empty/nested")).unwrap();
    let r = run(&target(&f.root), &Policy::empty());
    assert!(r.categories[0].items.is_empty());
    assert_eq!(r.total_bytes(), 0);
}

#[test]
fn the_root_itself_is_never_an_item() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let r = run(&target(&f.root), &Policy::empty());
    assert!(r.categories[0].items.iter().all(|i| i.path != f.root));
}

#[test]
fn min_age_splits_a_directory_instead_of_deleting_its_young_files() {
    let f = fx();
    write_file(&f.root.join("mixed/old.bin"), 10);
    write_file(&f.root.join("mixed/new.bin"), 20);
    write_file(&f.root.join("allold/x.bin"), 5);
    age_file(&f.root.join("mixed/old.bin"), 3 * DAY);
    age_file(&f.root.join("allold/x.bin"), 3 * DAY);
    age_dir(&f.root.join("allold"), 3 * DAY);
    age_dir(&f.root.join("mixed"), 3 * DAY);
    let t = target(&f.root).with_min_age(DAY);
    let cat = &run(&t, &Policy::empty()).categories[0];
    // "mixed" must NOT be reported whole: it contains a file that is too new.
    assert_eq!(names(cat, &f.root), ["allold", "mixed/old.bin"]);
    assert_eq!(cat.total_bytes(), 15);
}

#[test]
fn files_too_new_are_not_counted() {
    let f = fx();
    write_file(&f.root.join("new.bin"), 99);
    let t = target(&f.root).with_min_age(DAY);
    assert!(run(&t, &Policy::empty()).categories[0].items.is_empty());
}

#[test]
fn future_timestamps_do_not_qualify_for_min_age() {
    let f = fx();
    write_file(&f.root.join("f.bin"), 1);
    let file = fs::File::options()
        .write(true)
        .open(f.root.join("f.bin"))
        .unwrap();
    file.set_modified(SystemTime::now() + 10 * DAY).unwrap();
    drop(file);
    let t = target(&f.root).with_min_age(DAY);
    assert!(run(&t, &Policy::empty()).categories[0].items.is_empty());
}

#[test]
fn filter_selects_matching_files_only_and_never_rolls_up_a_mixed_directory() {
    let f = fx();
    write_file(&f.root.join("thumbcache_32.db"), 10);
    write_file(&f.root.join("ThumbCache_96.DB"), 20);
    write_file(&f.root.join("settings.ini"), 999);
    let t = target(&f.root).with_filter(Filter::only(["thumbcache_*.db"]));
    let cat = &run(&t, &Policy::empty()).categories[0];
    assert_eq!(cat.total_bytes(), 30);
    assert_eq!(cat.items.len(), 2);
}

#[test]
fn excluded_directories_are_pruned_and_block_rollup_of_their_parent() {
    let f = fx();
    write_file(&f.root.join("keep/inner/x.bin"), 40);
    write_file(&f.root.join("keep/other.bin"), 3);
    write_file(&f.root.join("free/y.bin"), 8);
    let t = target(&f.root).with_excludes([f.root.join("keep/inner")]);
    let cat = &run(&t, &Policy::empty()).categories[0];
    // "keep" contains the excluded folder, so it cannot be one item.
    assert_eq!(names(cat, &f.root), ["free", "keep/other.bin"]);
    assert_eq!(cat.total_bytes(), 11);
}

#[test]
fn links_are_not_followed_or_counted_and_block_rollup() {
    let f = fx();
    let outside = f.root.parent().unwrap().join("outside");
    write_file(&outside.join("secret.bin"), 1000);
    write_file(&f.root.join("d/a.bin"), 5);
    if !dir_link(&f.root.join("d/link"), &outside) {
        eprintln!("skipped: cannot create directory links here");
        return;
    }
    let cat = &run(&target(&f.root), &Policy::empty()).categories[0];
    assert_eq!(names(cat, &f.root), ["d/a.bin"]);
    assert_eq!(cat.total_bytes(), 5);
    assert!(cat.skipped_entries >= 1);
    assert!(outside.join("secret.bin").exists());
}

#[cfg(unix)]
#[test]
fn unreadable_directories_are_skipped_and_counted() {
    use std::os::unix::fs::PermissionsExt;
    let f = fx();
    write_file(&f.root.join("ok.bin"), 4);
    write_file(&f.root.join("locked/x.bin"), 9);
    let locked = f.root.join("locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read_dir(&locked).is_ok(); // running as root ignores modes
    let cat = run(&target(&f.root), &Policy::empty()).categories.remove(0);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if readable {
        return;
    }
    assert_eq!(names(&cat, &f.root), ["ok.bin"]);
    assert!(cat.skipped_entries >= 1);
}

#[test]
fn safety_refused_items_are_dropped_and_counted() {
    let f = fx();
    write_file(&f.root.join("secret/a.bin"), 100);
    write_file(&f.root.join("fine/b.bin"), 1);
    let policy = Policy::empty().with_tree(f.root.join("secret"));
    let cat = &run(&target(&f.root), &policy).categories[0];
    assert_eq!(names(cat, &f.root), ["fine"]);
    assert_eq!(cat.total_bytes(), 1);
    assert_eq!(cat.refused_items, 1);
}

#[test]
fn a_protected_root_is_refused_before_any_walk() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let policy = Policy::empty().with_tree(&f.root);
    let r = run(&target(&f.root), &policy);
    assert!(r.categories.is_empty());
    assert_eq!(r.skipped_targets.len(), 1);
    assert!(r.skipped_targets[0].reason.contains("refused by safety"));
}

#[test]
fn missing_roots_are_silently_absent() {
    let f = fx();
    let r = run(&target(&f.root.join("not-installed")), &Policy::empty());
    assert!(r.categories.is_empty());
    assert!(r.skipped_targets.is_empty());
}

#[test]
fn multiple_roots_are_combined() {
    let f = fx();
    let other = f.root.parent().unwrap().join("root2");
    write_file(&f.root.join("a.bin"), 1);
    write_file(&other.join("b.bin"), 2);
    let t = Target::new("t", "T", "d", Risk::Safe, DeleteMode::PermanentCache)
        .with_roots([f.root.clone(), other]);
    assert_eq!(run(&t, &Policy::empty()).categories[0].total_bytes(), 3);
}

#[test]
fn elevated_and_advanced_targets_are_skipped_with_a_reason() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let elevated = target(&f.root).needs_elevation();
    let mut advanced = target(&f.root);
    advanced.id = "adv".into();
    advanced.risk = Risk::Advanced;

    let r = run(&elevated, &Policy::empty());
    assert!(r.categories.is_empty());
    assert!(r.skipped_targets[0].reason.contains("administrator"));

    let r = run(&advanced, &Policy::empty());
    assert!(r.categories.is_empty());
    assert!(r.skipped_targets[0].reason.contains("disabled"));

    let r = scan(
        std::slice::from_ref(&advanced),
        &Policy::empty(),
        &ScanOptions {
            include_advanced: true,
            ..Default::default()
        },
        &NullSink,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(r.categories.len(), 1);
    // Elevation still wins over the advanced toggle.
    let r = scan(
        std::slice::from_ref(&elevated),
        &Policy::empty(),
        &ScanOptions {
            include_advanced: true,
            ..Default::default()
        },
        &NullSink,
        &CancelToken::new(),
    )
    .unwrap();
    assert!(r.categories.is_empty());
}

#[test]
fn a_cancelled_token_stops_the_scan() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 1);
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = scan(
        &[target(&f.root)],
        &Policy::empty(),
        &ScanOptions::default(),
        &NullSink,
        &cancel,
    );
    assert!(matches!(r, Err(ScanError::Cancelled)));
}

#[test]
fn cancel_token_clones_share_state() {
    let a = CancelToken::new();
    let b = a.clone();
    assert!(!b.is_cancelled());
    a.cancel();
    assert!(b.is_cancelled());
}

#[test]
fn progress_is_reported_and_final_update_matches_totals() {
    let f = fx();
    for i in 0..600 {
        write_file(&f.root.join(format!("d{}/f{i}.bin", i % 5)), 2);
    }
    let calls = AtomicU64::new(0);
    let last_bytes = AtomicU64::new(0);
    let last_files = AtomicU64::new(0);
    let sink = |p: &Progress<'_>| {
        assert_eq!(p.target_id, "t");
        calls.fetch_add(1, Ordering::Relaxed);
        last_bytes.fetch_max(p.bytes_found, Ordering::Relaxed);
        last_files.fetch_max(p.files_seen, Ordering::Relaxed);
    };
    let r = scan(
        &[target(&f.root)],
        &Policy::empty(),
        &ScanOptions::default(),
        &sink,
        &CancelToken::new(),
    )
    .unwrap();
    // 600 files => at least two periodic updates plus the final one.
    assert!(calls.load(Ordering::Relaxed) >= 3);
    assert_eq!(last_files.load(Ordering::Relaxed), 600);
    assert_eq!(last_bytes.load(Ordering::Relaxed), 1200);
    assert_eq!(r.total_bytes(), 1200);
}

#[test]
fn the_scan_never_modifies_the_filesystem() {
    let f = fx();
    write_file(&f.root.join("a/b.bin"), 3);
    write_file(&f.root.join("c.bin"), 4);
    let snapshot = |p: &Path| -> Vec<(String, u64)> {
        let mut v = Vec::new();
        let mut stack = vec![p.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in fs::read_dir(d).unwrap() {
                let e = e.unwrap();
                let md = e.metadata().unwrap();
                v.push((e.path().display().to_string(), md.len()));
                if md.is_dir() {
                    stack.push(e.path());
                }
            }
        }
        v.sort();
        v
    };
    let before = snapshot(&f.root);
    run(&target(&f.root), &Policy::empty());
    assert_eq!(snapshot(&f.root), before);
}

#[test]
fn result_serializes_to_json_with_expected_shape() {
    let f = fx();
    write_file(&f.root.join("a.bin"), 3);
    let r = run(&target(&f.root), &Policy::empty());
    let v: serde_json::Value = serde_json::to_value(&r).unwrap();
    assert_eq!(v["categories"][0]["target_id"], "t");
    assert_eq!(v["categories"][0]["risk"], "safe");
    assert_eq!(v["categories"][0]["items"][0]["bytes"], 3);
    assert!(v["skipped_targets"].as_array().unwrap().is_empty());
}

#[test]
fn an_unusable_root_does_not_hide_items_under_a_good_root() {
    // Regression for the real-machine Recycle Bin case: one unreadable/refused root
    // among several must not cause items under the others to be refused.
    let f = fx();
    let bad = f.root.parent().unwrap().join("bad-root");
    write_file(&bad.join("x.bin"), 50);
    write_file(&f.root.join("ok.bin"), 5);
    let t = Target::new("t", "T", "d", Risk::Safe, DeleteMode::PermanentCache)
        .with_roots([bad.clone(), f.root.clone()]);
    let policy = Policy::empty().with_tree(&bad);
    let cat = &run(&t, &policy).categories[0];
    assert_eq!(names(cat, &f.root), ["ok.bin"]);
    assert_eq!(cat.refused_items, 0);
    assert_eq!(cat.total_bytes(), 5);
}

#[test]
fn non_unicode_paths_are_reported_and_survive_json() {
    // Regression: a Recycle Bin entry with an invalid-Unicode name made `scan --json` fail.
    let f = fx();
    write_file(&f.root.join("good.bin"), 5);
    let odd = f.root.join(non_unicode_name());
    if fs::write(&odd, b"xxxxxxxxxx").is_err() {
        eprintln!("skipped: filesystem rejects non-Unicode names");
        return;
    }
    let r = run(&target(&f.root), &Policy::empty());
    let cat = &r.categories[0];
    assert_eq!(cat.items.len(), 2);
    assert_eq!(cat.total_bytes(), 15);
    assert!(cat.items.iter().any(|i| i.path == odd));
    let back: ScanResult = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(back, r);
    // The path that comes back is the exact one, so it can still be authorized.
    let item = back.categories[0]
        .items
        .iter()
        .find(|i| i.path == odd)
        .unwrap();
    assert!(item.path.exists());
}

#[test]
fn a_recently_changed_directory_is_never_reported_whole() {
    // All files inside are old, but the folder itself changed recently: something may
    // have just been added or removed, so only the old files are offered.
    let f = fx();
    write_file(&f.root.join("fresh-dir/old.bin"), 10);
    age_file(&f.root.join("fresh-dir/old.bin"), 5 * DAY);
    write_file(&f.root.join("stale-dir/old.bin"), 20);
    age_file(&f.root.join("stale-dir/old.bin"), 5 * DAY);
    age_dir(&f.root.join("stale-dir"), 5 * DAY);
    let t = target(&f.root).with_min_age(DAY);
    let cat = &run(&t, &Policy::empty()).categories[0];
    assert_eq!(names(cat, &f.root), ["fresh-dir/old.bin", "stale-dir"]);
    assert_eq!(cat.total_bytes(), 30);
}

#[test]
fn age_policy_precedence_is_per_target_then_global_then_target_default() {
    let t = target(Path::new("/x")).with_min_age(7 * DAY);
    let mut p = AgePolicy::default();
    assert_eq!(p.effective(&t), Some(7 * DAY));
    p.all = Some(2 * DAY);
    assert_eq!(p.effective(&t), Some(2 * DAY));
    p.per_target.insert("t".into(), Duration::ZERO);
    assert_eq!(p.effective(&t), Some(Duration::ZERO));
    p.per_target.insert("other".into(), DAY);
    assert_eq!(p.effective(&t), Some(Duration::ZERO));
    // A target with no default and no override has no age requirement.
    assert_eq!(
        AgePolicy::default().effective(&target(Path::new("/x"))),
        None
    );
}

#[test]
fn age_policy_overrides_change_what_a_scan_reports() {
    let f = fx();
    write_file(&f.root.join("new.bin"), 10);
    write_file(&f.root.join("mid.bin"), 20);
    age_file(&f.root.join("mid.bin"), 3 * DAY);
    let t = target(&f.root).with_min_age(7 * DAY);
    let scan_with = |ages: AgePolicy| {
        scan(
            std::slice::from_ref(&t),
            &Policy::empty(),
            &ScanOptions {
                ages,
                ..Default::default()
            },
            &NullSink,
            &CancelToken::new(),
        )
        .unwrap()
        .categories
        .remove(0)
    };
    // Target default (7 days): nothing qualifies.
    assert_eq!(scan_with(AgePolicy::default()).total_bytes(), 0);
    // Global 1 day: only the 3-day-old file.
    let one_day = AgePolicy {
        all: Some(DAY),
        ..Default::default()
    };
    assert_eq!(scan_with(one_day).total_bytes(), 20);
    // Per-target zero: everything, including the brand-new file.
    let mut zero = AgePolicy::default();
    zero.per_target.insert("t".into(), Duration::ZERO);
    assert_eq!(scan_with(zero).total_bytes(), 30);
}

#[test]
fn age_policy_round_trips_through_json() {
    let mut p = AgePolicy {
        all: Some(DAY),
        ..Default::default()
    };
    p.per_target.insert("win.temp".into(), Duration::ZERO);
    let json = serde_json::to_string(&p).unwrap();
    assert_eq!(serde_json::from_str::<AgePolicy>(&json).unwrap(), p);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn files_held_open_are_skipped_and_reported() {
    let f = fx();
    write_file(&f.root.join("idle.bin"), 10);
    write_file(&f.root.join("busy.bin"), 25);
    let _held = fs::File::open(f.root.join("busy.bin")).unwrap();
    let r = run(&target(&f.root), &Policy::empty());
    let cat = &r.categories[0];
    assert_eq!(names(cat, &f.root), ["idle.bin"]);
    assert_eq!(cat.in_use_files, 1);
    assert_eq!(cat.in_use_bytes, 25);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn an_in_use_file_stops_its_folder_being_reported_whole() {
    let f = fx();
    write_file(&f.root.join("dir/a.bin"), 1);
    write_file(&f.root.join("dir/b.bin"), 2);
    let _held = fs::File::open(f.root.join("dir/b.bin")).unwrap();
    let cat = &run(&target(&f.root), &Policy::empty()).categories[0];
    assert_eq!(names(cat, &f.root), ["dir/a.bin"]);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn in_use_detection_can_be_turned_off() {
    let f = fx();
    write_file(&f.root.join("busy.bin"), 25);
    let _held = fs::File::open(f.root.join("busy.bin")).unwrap();
    let r = scan(
        &[target(&f.root)],
        &Policy::empty(),
        &ScanOptions {
            detect_in_use: false,
            ..Default::default()
        },
        &NullSink,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(r.categories[0].total_bytes(), 25);
    assert_eq!(r.categories[0].in_use_files, 0);
}
