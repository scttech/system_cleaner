use std::fs;
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use tempfile::TempDir;

use super::*;
use crate::testutil::dir_link;

struct Fx {
    _tmp: TempDir,
    root: PathBuf,
    outside: PathBuf,
    roots: Vec<PathBuf>,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("root");
    let outside = base.join("outside");
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(root.join("a/file.txt"), b"x").unwrap();
    fs::write(outside.join("secret.txt"), b"x").unwrap();
    Fx {
        _tmp: tmp,
        roots: vec![root.clone()],
        root,
        outside,
    }
}

fn run(fx: &Fx, path: &Path, policy: &Policy) -> Result<AuthorizedPath, Refusal> {
    authorize(
        path,
        &Intent {
            action: Action::Trash,
            roots: &fx.roots,
        },
        policy,
    )
}

/// Appends `rest` by plain string concatenation. `PathBuf::join` onto a Windows verbatim
/// path silently normalizes away `..`, which would hide exactly what these tests probe.
fn raw(base: &Path, rest: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}{}{rest}",
        base.display(),
        std::path::MAIN_SEPARATOR
    ))
}

#[test]
fn allows_file_and_dir_inside_root() {
    let f = fx();
    let p = Policy::empty();
    let file = run(&f, &f.root.join("a/file.txt"), &p).unwrap();
    assert_eq!(file.action(), Action::Trash);
    assert!(file.path().ends_with("file.txt"));
    run(&f, &f.root.join("a/b"), &p).unwrap();
}

#[test]
fn refuses_relative_path() {
    let f = fx();
    assert_eq!(
        run(&f, Path::new("a/file.txt"), &Policy::empty()).unwrap_err(),
        Refusal::NotAbsolute
    );
}

#[test]
fn refuses_parent_traversal_even_when_it_stays_inside() {
    let f = fx();
    let p = raw(&f.root, "a/b/../file.txt");
    assert_eq!(
        run(&f, &p, &Policy::empty()).unwrap_err(),
        Refusal::ParentTraversal
    );
}

#[test]
fn refuses_parent_traversal_escaping_root() {
    let f = fx();
    let p = raw(&f.root, "../outside/secret.txt");
    assert_eq!(
        run(&f, &p, &Policy::empty()).unwrap_err(),
        Refusal::ParentTraversal
    );
}

#[test]
fn refuses_path_outside_root() {
    let f = fx();
    assert_eq!(
        run(&f, &f.outside.join("secret.txt"), &Policy::empty()).unwrap_err(),
        Refusal::OutsideRoots
    );
}

#[test]
fn refuses_sibling_sharing_a_name_prefix() {
    let f = fx();
    let sibling = f.root.parent().unwrap().join("root_evil");
    fs::create_dir_all(&sibling).unwrap();
    assert_eq!(
        run(&f, &sibling, &Policy::empty()).unwrap_err(),
        Refusal::OutsideRoots
    );
}

#[test]
fn refuses_the_root_itself() {
    let f = fx();
    assert_eq!(
        run(&f, &f.root, &Policy::empty()).unwrap_err(),
        Refusal::IsRoot
    );
}

#[test]
fn refuses_missing_path() {
    let f = fx();
    assert_eq!(
        run(&f, &f.root.join("nope.txt"), &Policy::empty()).unwrap_err(),
        Refusal::NotFound
    );
}

#[test]
fn refuses_filesystem_root() {
    let f = fx();
    let top = std::env::current_dir()
        .unwrap()
        .ancestors()
        .last()
        .unwrap()
        .to_path_buf();
    assert_eq!(
        run(&f, &top, &Policy::empty()).unwrap_err(),
        Refusal::NoParent
    );
}

#[test]
fn refuses_with_no_roots() {
    let f = fx();
    let r = authorize(
        &f.root.join("a/file.txt"),
        &Intent {
            action: Action::Trash,
            roots: &[],
        },
        &Policy::empty(),
    );
    assert_eq!(r.unwrap_err(), Refusal::OutsideRoots);
}

#[test]
fn allowed_when_any_root_matches() {
    let f = fx();
    let roots = vec![f.outside.clone(), f.root.clone()];
    authorize(
        &f.root.join("a/file.txt"),
        &Intent {
            action: Action::Trash,
            roots: &roots,
        },
        &Policy::empty(),
    )
    .unwrap();
}

#[test]
fn refuses_path_inside_protected_tree() {
    let f = fx();
    let policy = Policy::empty().with_tree(f.root.join("a"));
    assert_eq!(
        run(&f, &f.root.join("a/file.txt"), &policy).unwrap_err(),
        Refusal::Protected
    );
    assert_eq!(
        run(&f, &f.root.join("a"), &policy).unwrap_err(),
        Refusal::Protected
    );
}

#[test]
fn refuses_ancestor_of_protected_tree() {
    let f = fx();
    let policy = Policy::empty().with_tree(f.root.join("a/b"));
    assert_eq!(
        run(&f, &f.root.join("a"), &policy).unwrap_err(),
        Refusal::ContainsProtected
    );
    // Siblings of the protected tree remain fine.
    run(&f, &f.root.join("a/file.txt"), &policy).unwrap();
}

#[test]
fn exact_protection_covers_only_that_directory() {
    let f = fx();
    let policy = Policy::empty().with_exact(f.root.join("a"));
    assert_eq!(
        run(&f, &f.root.join("a"), &policy).unwrap_err(),
        Refusal::Protected
    );
    run(&f, &f.root.join("a/file.txt"), &policy).unwrap();
}

#[test]
fn refuses_root_that_is_protected() {
    let f = fx();
    let policy = Policy::empty().with_tree(&f.root);
    assert!(matches!(
        run(&f, &f.root.join("a/file.txt"), &policy).unwrap_err(),
        Refusal::BadRoot(_)
    ));
}

#[test]
fn root_containing_a_protected_subtree_is_usable_but_subtree_stays_protected() {
    let f = fx();
    let policy = Policy::empty().with_tree(f.root.join("a"));
    let roots = vec![f.root.parent().unwrap().to_path_buf()];
    let intent = Intent {
        action: Action::Trash,
        roots: &roots,
    };
    assert_eq!(
        authorize(&f.root.join("a/file.txt"), &intent, &policy).unwrap_err(),
        Refusal::Protected
    );
    assert_eq!(
        authorize(&f.root.join("a"), &intent, &policy).unwrap_err(),
        Refusal::Protected
    );
    authorize(&f.outside.join("secret.txt"), &intent, &policy).unwrap();
}

#[test]
fn refuses_filesystem_root_as_a_target_root() {
    let f = fx();
    let top = std::env::current_dir()
        .unwrap()
        .ancestors()
        .last()
        .unwrap()
        .to_path_buf();
    let roots = vec![top];
    let r = authorize(
        &f.root.join("a/file.txt"),
        &Intent {
            action: Action::Trash,
            roots: &roots,
        },
        &Policy::empty(),
    );
    assert!(matches!(r.unwrap_err(), Refusal::BadRoot(_)));
}

#[test]
fn refuses_nonexistent_root() {
    let f = fx();
    let roots = vec![f.root.join("missing")];
    let r = authorize(
        &f.root.join("a/file.txt"),
        &Intent {
            action: Action::Trash,
            roots: &roots,
        },
        &Policy::empty(),
    );
    assert!(matches!(r.unwrap_err(), Refusal::BadRoot(_)));
}

#[test]
fn refuses_link_as_final_component() {
    let f = fx();
    let link = f.root.join("link");
    if !dir_link(&link, &f.outside) {
        eprintln!("skipped: cannot create directory links here");
        return;
    }
    assert_eq!(run(&f, &link, &Policy::empty()).unwrap_err(), Refusal::Link);
}

#[test]
fn refuses_escape_through_intermediate_link() {
    let f = fx();
    let link = f.root.join("link");
    if !dir_link(&link, &f.outside) {
        eprintln!("skipped: cannot create directory links here");
        return;
    }
    assert_eq!(
        run(&f, &link.join("secret.txt"), &Policy::empty()).unwrap_err(),
        Refusal::OutsideRoots
    );
    assert!(f.outside.join("secret.txt").exists());
}

#[test]
fn allows_link_that_stays_inside_root() {
    let f = fx();
    let link = f.root.join("inner");
    if !dir_link(&link, &f.root.join("a")) {
        eprintln!("skipped: cannot create directory links here");
        return;
    }
    // Reached through the link, but resolves to a real location inside the root.
    let ap = run(&f, &link.join("file.txt"), &Policy::empty()).unwrap();
    assert!(ap.path().ends_with("file.txt"));
}

#[cfg(unix)]
#[test]
fn refuses_file_symlink() {
    let f = fx();
    let link = f.root.join("flink");
    std::os::unix::fs::symlink(f.outside.join("secret.txt"), &link).unwrap();
    assert_eq!(run(&f, &link, &Policy::empty()).unwrap_err(), Refusal::Link);
}

#[cfg(windows)]
#[test]
fn protection_ignores_case_on_windows() {
    let f = fx();
    let policy = Policy::empty().with_tree(f.root.join("A"));
    assert_eq!(
        run(&f, &f.root.join("a/file.txt"), &policy).unwrap_err(),
        Refusal::Protected
    );
}

#[cfg(windows)]
#[test]
fn accepts_non_verbatim_and_verbatim_spellings_alike() {
    let f = fx();
    let verbatim = f.root.join("a/file.txt");
    let plain = PathBuf::from(verbatim.to_string_lossy().trim_start_matches(r"\\?\"));
    let policy = Policy::empty().with_tree(f.root.join("a"));
    assert_eq!(run(&f, &plain, &policy).unwrap_err(), Refusal::Protected);
}

#[test]
fn built_in_policy_protects_home_and_documents() {
    let policy = Policy::for_current_os();
    if let Some(home) = dirs::home_dir() {
        let key = platform::compare_key(&home);
        assert_eq!(policy.check(&key), Err(Refusal::Protected));
        // An ancestor of home would sweep it away with it.
        if let Some(parent) = home.parent() {
            let key = platform::compare_key(parent);
            // Either way it is refused; on Linux `/home` is itself a protected folder.
            assert!(matches!(
                policy.check(&key),
                Err(Refusal::ContainsProtected | Refusal::Protected)
            ));
        }
    }
    if let Some(docs) = dirs::document_dir() {
        let key = platform::compare_key(&docs.join("anything.txt"));
        assert_eq!(policy.check(&key), Err(Refusal::Protected));
    }
}

#[test]
fn built_in_policy_protects_system_dirs() {
    let policy = Policy::for_current_os();
    #[cfg(windows)]
    let sys = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    #[cfg(not(windows))]
    let sys = PathBuf::from("/usr/bin");
    let key = platform::compare_key(&sys);
    assert_eq!(policy.check(&key), Err(Refusal::Protected));
}

#[test]
fn temp_fixtures_are_not_blocked_by_built_in_policy() {
    // Guards against the built-in policy being so broad it makes the tool useless.
    let f = fx();
    run(&f, &f.root.join("a/file.txt"), &Policy::for_current_os()).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever path is assembled from these pieces, a successful authorization must
    /// resolve strictly inside the root, and `..` must never succeed.
    #[test]
    fn never_authorizes_outside_root(
        segs in prop::collection::vec(
            prop::sample::select(vec!["a", "b", "..", ".", "outside", "root", "link", "file.txt", "secret.txt"]),
            1..8,
        )
    ) {
        let f = fx();
        let _ = dir_link(&f.root.join("link"), &f.outside);
        let p = raw(&f.root, &segs.join(std::path::MAIN_SEPARATOR_STR));
        let result = run(&f, &p, &Policy::empty());
        if segs.contains(&"..") {
            prop_assert!(result.is_err());
        }
        if let Ok(ap) = result {
            let rk = platform::compare_key(&f.root);
            let k = platform::compare_key(ap.path());
            prop_assert!(k.starts_with(&rk) && k != rk);
        }
    }
}

#[test]
fn an_unusable_root_does_not_poison_the_other_roots() {
    // Regression: another user's Recycle Bin folder (access denied) made every item
    // under the user's own bin get refused.
    let f = fx();
    let roots = vec![
        f.root.join("missing"),
        f.root.clone(),
        f.root.join("also-missing"),
    ];
    let r = authorize(
        &f.root.join("a/file.txt"),
        &Intent {
            action: Action::Trash,
            roots: &roots,
        },
        &Policy::empty(),
    );
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn a_protected_root_in_the_list_is_ignored_not_trusted() {
    let f = fx();
    // `outside` is protected, so listing it as a root must not make its files eligible.
    let policy = Policy::empty().with_tree(&f.outside);
    let roots = vec![f.outside.clone(), f.root.clone()];
    let intent = Intent {
        action: Action::Trash,
        roots: &roots,
    };
    assert_eq!(
        authorize(&f.outside.join("secret.txt"), &intent, &policy).unwrap_err(),
        Refusal::OutsideRoots
    );
    authorize(&f.root.join("a/file.txt"), &intent, &policy).unwrap();
}

#[test]
fn check_root_accepts_good_and_rejects_protected_and_missing_roots() {
    let f = fx();
    assert!(check_root(&f.root, &Policy::empty()).is_ok());
    assert!(matches!(
        check_root(&f.root, &Policy::empty().with_tree(&f.root)),
        Err(Refusal::BadRoot(_))
    ));
    assert!(matches!(
        check_root(&f.root.join("nope"), &Policy::empty()),
        Err(Refusal::BadRoot(_))
    ));
}
