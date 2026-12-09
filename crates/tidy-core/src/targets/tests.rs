use std::collections::HashSet;
use std::ffi::OsStr;

use super::*;
use crate::safety::{Policy, Refusal};

/// Fake locations inside a temp dir, so builders can be exercised on any machine.
fn fake(tmp: &Path) -> Locations {
    let home = tmp.join("home");
    Locations {
        cache: home.join("cache"),
        local_data: home.join("local"),
        temp: tmp.join("tmp"),
        program_data: Some(tmp.join("ProgramData")),
        system_root: Some(tmp.join("Windows")),
        system_drive: Some(tmp.join("C")),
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
        // Permanent deletion is reserved for Safe caches and for emptying a trash bin.
        if t.mode == DeleteMode::PermanentCache && t.risk != Risk::Safe {
            assert!(
                t.id.contains("trash") || t.id.contains("recycle") || t.needs_elevation,
                "{} deletes permanently but is not Safe",
                t.id
            );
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
