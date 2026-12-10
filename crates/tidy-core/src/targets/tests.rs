use std::collections::HashSet;
use std::ffi::OsStr;

use super::*;
use crate::plan::{DeleteMode, RebuildCost, Risk};
use crate::safety::{Policy, Refusal};

/// Fake locations inside a temp dir, so builders can be exercised on any machine.
fn fake(tmp: &Path) -> Locations {
    let home = tmp.join("home");
    Locations {
        cache: home.join("cache"),
        local_data: home.join("local"),
        data: home.join("roaming"),
        temp: tmp.join("tmp"),
        program_data: Some(tmp.join("ProgramData")),
        system_root: Some(tmp.join("Windows")),
        local_drives: vec![tmp.join("C"), tmp.join("D")],
        home,
    }
}

#[test]
fn filter_any_matches_everything() {
    assert!(Filter::any().matches(OsStr::new("whatever.bin")));
}

#[test]
fn filter_only_matches_globs_case_insensitively() {
    let f = Filter::only(["thumbcache_*.db", "iconcache_*.db"]);
    assert!(f.matches(OsStr::new("thumbcache_256.db")));
    assert!(f.matches(OsStr::new("ThumbCache_96.DB")));
    assert!(f.matches(OsStr::new("iconcache_idx.db")));
    assert!(!f.matches(OsStr::new("thumbcache_256.txt")));
    assert!(!f.matches(OsStr::new("notes.db")));
}

#[test]
fn filter_only_with_no_patterns_matches_nothing() {
    assert!(!Filter::only(Vec::<String>::new()).matches(OsStr::new("a")));
}

#[test]
fn target_builder_sets_fields() {
    let t = Target::new("id", "Label", "Desc", Risk::Review, DeleteMode::Trash)
        .with_roots([PathBuf::from("/r")])
        .with_excludes([PathBuf::from("/r/x")])
        .with_min_age(DAY)
        .owner_only()
        .needs_elevation();
    assert_eq!(t.id, "id");
    assert_eq!(t.roots, [PathBuf::from("/r")]);
    assert_eq!(t.excludes, [PathBuf::from("/r/x")]);
    assert_eq!(t.min_age, Some(DAY));
    assert!(t.owner_only && t.needs_elevation);
}

#[test]
fn builtin_targets_are_well_formed() {
    let tmp = tempfile::tempdir().unwrap();
    let targets = builtin(&fake(tmp.path()));
    assert!(!targets.is_empty());

    let mut ids = HashSet::new();
    for t in &targets {
        assert!(ids.insert(t.id.clone()), "duplicate target id {}", t.id);
        assert!(!t.label.is_empty() && !t.description.is_empty(), "{}", t.id);
        for r in t.roots.iter().chain(&t.excludes) {
            assert!(r.is_absolute(), "{}: {} is not absolute", t.id, r.display());
        }
        // Anything that needs elevation must never be pre-selected or shown by default.
        if t.needs_elevation {
            assert_eq!(t.risk, Risk::Advanced, "{}", t.id);
        }
        // Permanent deletion is reserved for Safe caches, for emptying a trash bin, and for
        // developer caches (pure, regenerable caches: Review because they are slow to
        // rebuild, not because anything is lost).
        if t.mode == DeleteMode::PermanentCache && t.risk != Risk::Safe {
            assert!(
                t.id.contains("trash")
                    || t.id.contains("recycle")
                    || t.id.starts_with("dev.")
                    // A developer cache too, but it keeps its platform prefix.
                    || t.id == "mac.xcode-derived-data"
                    || t.needs_elevation,
                "{} deletes permanently but is not Safe",
                t.id
            );
        }
    }
}

#[test]
fn every_builtin_target_explains_its_impact() {
    let tmp = tempfile::tempdir().unwrap();
    for t in builtin(&fake(tmp.path())) {
        let impact = t
            .impact
            .unwrap_or_else(|| panic!("{} has no impact note", t.id));
        assert!(!impact.note.is_empty(), "{}", t.id);
    }
}

#[test]
fn developer_caches_are_present_and_never_preselected() {
    let tmp = tempfile::tempdir().unwrap();
    let targets = builtin(&fake(tmp.path()));
    let dev: Vec<_> = targets
        .iter()
        .filter(|t| t.id.starts_with("dev."))
        .collect();
    assert!(
        dev.len() >= 8,
        "expected developer cache targets, got {}",
        dev.len()
    );
    assert!(dev.iter().all(|t| t.risk == Risk::Review));
    // Anything with a real rebuild cost must be Review or Advanced, never Safe.
    for t in &targets {
        if t.impact
            .as_ref()
            .is_some_and(|i| i.rebuild >= RebuildCost::Moderate)
        {
            assert_ne!(t.risk, Risk::Safe, "{} costs time to rebuild", t.id);
        }
    }
}

#[test]
fn builtin_roots_do_not_overlap_unless_excluded() {
    let tmp = tempfile::tempdir().unwrap();
    // Create the browser profile dirs so the browser targets are populated too.
    let loc = fake(tmp.path());
    for p in [
        loc.cache.join("google-chrome/Default/Cache/x"),
        loc.cache.join("mozilla/firefox/abc.default/cache2/x"),
        loc.cache.join("Google/Chrome/Default/Cache/x"),
        loc.cache.join("Firefox/Profiles/abc.default/cache2/x"),
        loc.local_data
            .join("Google/Chrome/User Data/Default/Cache/x"),
        loc.local_data
            .join("Mozilla/Firefox/Profiles/abc.default/cache2/x"),
        loc.local_data.join("JetBrains/Rider2024.1/caches/x"),
        loc.cache.join("JetBrains/Rider2024.1/caches/x"),
        loc.cache.join("pip/x"),
        loc.cache.join("yarn/x"),
        loc.cache.join("go-build/x"),
        loc.cache.join("ms-playwright/x"),
        loc.cache.join("puppeteer/x"),
        loc.cache.join("Yarn/x"),
        loc.local_data.join("pip/Cache/x"),
        loc.local_data.join("npm-cache/x"),
        loc.home.join(".cargo/registry/cache/x"),
        loc.home.join(".gradle/caches/x"),
        loc.home.join(".npm/_cacache/x"),
    ] {
        crate::testutil::write_file(&p, 1);
    }
    let targets = builtin(&loc);
    for a in &targets {
        for b in &targets {
            if a.id == b.id {
                continue;
            }
            for ra in &a.roots {
                for rb in &b.roots {
                    if rb.starts_with(ra) {
                        let excluded = a.excludes.iter().any(|x| rb.starts_with(x));
                        assert!(
                            excluded,
                            "{} root {} contains {} root {} without excluding it",
                            a.id,
                            ra.display(),
                            b.id,
                            rb.display()
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn builtin_roots_are_never_protected_on_this_machine() {
    // Uses the real locations and the real policy, but only compares paths: nothing is
    // read beyond listing browser profile folders, and nothing is modified.
    let Some(loc) = Locations::detect() else {
        return;
    };
    let policy = Policy::for_current_os();
    for t in builtin(&loc).iter().filter(|t| !t.needs_elevation) {
        for r in &t.roots {
            assert_ne!(
                policy.check_path(r),
                Err(Refusal::Protected),
                "{}: root {} is protected",
                t.id,
                r.display()
            );
        }
    }
}

#[test]
fn detect_finds_home() {
    if let Some(loc) = Locations::detect() {
        assert!(loc.home.is_absolute());
        assert!(loc.temp.is_absolute());
        assert_eq!(loc.system_root.is_some(), cfg!(windows));
    }
}

#[test]
fn roots_built_from_slash_strings_use_uniform_separators() {
    let t = Target::new("id", "L", "D", Risk::Safe, DeleteMode::Trash)
        .with_roots([PathBuf::from("/base").join("a/b/c")])
        .with_excludes([PathBuf::from("/base").join("a/b")]);
    let sep = std::path::MAIN_SEPARATOR;
    for p in t.roots.iter().chain(&t.excludes) {
        let s = p.to_string_lossy();
        let other = if sep == '/' { '\\' } else { '/' };
        assert!(!s.contains(other), "mixed separators in {s}");
    }
    assert!(t.roots[0].starts_with(&t.excludes[0]));
}

#[cfg(windows)]
#[test]
fn windows_normalization_and_keys() {
    use crate::platform::{compare_key, normalize_separators};
    assert_eq!(
        normalize_separators(PathBuf::from(
            r"C:\Users\x\AppData\Local\Google/Chrome/User Data"
        )),
        PathBuf::from(r"C:\Users\x\AppData\Local\Google\Chrome\User Data")
    );
    // Verbatim paths keep their slashes: there they are legal file-name characters.
    let verbatim = PathBuf::from(r"\\?\C:\a/b");
    assert_eq!(normalize_separators(verbatim.clone()), verbatim);
    // Keys treat both separators alike and ignore case and the verbatim prefix.
    assert_eq!(
        compare_key(Path::new(r"\\?\C:\Users\X/Foo")),
        compare_key(Path::new(r"c:\users\x\foo"))
    );
}
