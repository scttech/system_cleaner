use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::*;
use crate::safety::AuthorizedPath;

#[derive(Default)]
struct FakeTrash(Mutex<Vec<PathBuf>>);

impl Disposer for FakeTrash {
    fn delete(&self, _: &AuthorizedPath) -> io::Result<()> {
        panic!("browser data must never be permanently deleted");
    }
    fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
        self.0.lock().unwrap().push(p.path().to_path_buf());
        fs::remove_file(p.path())
    }
}

struct Fx {
    dir: tempfile::TempDir,
    browsers: Vec<BrowserDir>,
    audit: AuditLog,
    trash: FakeTrash,
}

/// Things that must survive, whatever is chosen.
const KEEP: &[&str] = &[
    "chrome/Default/Bookmarks",
    "chrome/Default/Login Data",
    "chrome/Default/Web Data",
    "chrome/Default/Preferences",
    "chrome/Default/Favicons",
    "chrome/Local State",
    "chrome/Crashpad/History",
    "firefox/abc.default/places.sqlite",
    "firefox/abc.default/logins.json",
    "firefox/abc.default/key4.db",
];

const CLEARABLE: &[&str] = &[
    "chrome/Default/Network/Cookies",
    "chrome/Default/History",
    "chrome/Default/Visited Links",
    "chrome/Profile 1/History",
    "firefox/abc.default/cookies.sqlite",
];

fn fx() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    for file in KEEP.iter().chain(CLEARABLE) {
        let p = dir.path().join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"12345").unwrap();
    }
    let at = |browser, name: &str| BrowserDir {
        browser,
        root: dir.path().join(name),
    };
    Fx {
        browsers: vec![
            at(Browser::Chrome, "chrome"),
            at(Browser::Firefox, "firefox"),
        ],
        audit: AuditLog::open(dir.path().join("audit.jsonl")).unwrap(),
        trash: FakeTrash::default(),
        dir,
    }
}

fn ids(items: &[Item]) -> Vec<String> {
    items.iter().map(|i| i.id.clone()).collect()
}

fn run(f: &Fx, chosen: &[&str], running: &[Browser], dry_run: bool) -> CleanReport {
    let chosen: Vec<String> = chosen.iter().map(|s| s.to_string()).collect();
    clear(
        &chosen,
        &find(&f.browsers, running),
        &Policy::empty(),
        &f.trash,
        &f.audit,
        dry_run,
        &CancelToken::new(),
    )
    .unwrap()
}

fn exists(root: &Path, file: &str) -> bool {
    root.join(file).exists()
}

#[test]
fn finds_cookies_and_history_per_profile_and_no_firefox_history() {
    let f = fx();
    let found = find(&f.browsers, &[]);
    assert_eq!(
        ids(&found),
        [
            "chrome/Default/cookies",
            "chrome/Default/history",
            "chrome/Profile 1/history",
            "firefox/abc.default/cookies",
        ]
    );
    // Both history files.
    assert_eq!(found[1].bytes, 10);
}

#[test]
fn clearing_everything_leaves_passwords_and_bookmarks() {
    let f = fx();
    let all = ids(&find(&f.browsers, &[]));
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let report = run(&f, &all, &[], false);
    assert!(report.items.iter().all(|i| i.outcome == Outcome::Done));
    for file in CLEARABLE {
        assert!(!exists(f.dir.path(), file), "{file}");
    }
    for file in KEEP {
        assert!(exists(f.dir.path(), file), "{file}");
    }
    assert_eq!(f.audit.read_all().unwrap().len(), CLEARABLE.len());
}

#[test]
fn only_what_was_chosen_is_cleared() {
    let f = fx();
    run(&f, &["chrome/Default/cookies", "no/such/thing"], &[], false);
    assert_eq!(f.trash.0.lock().unwrap().len(), 1);
    assert!(exists(f.dir.path(), "chrome/Default/History"));
    assert!(run(&f, &[], &[], false).items.is_empty());
}

#[test]
fn a_browser_that_is_open_is_left_alone() {
    let f = fx();
    let report = run(
        &f,
        &["chrome/Default/cookies", "firefox/abc.default/cookies"],
        &[Browser::Chrome],
        false,
    );
    assert_eq!(report.items[0].outcome, Outcome::SkippedInUse);
    assert_eq!(report.items[1].outcome, Outcome::Done);
    assert!(exists(f.dir.path(), "chrome/Default/Network/Cookies"));
}

#[test]
fn a_dry_run_changes_and_logs_nothing() {
    let f = fx();
    let report = run(&f, &["chrome/Default/history"], &[], true);
    assert!(report
        .items
        .iter()
        .all(|i| i.outcome == Outcome::WouldClean));
    assert!(exists(f.dir.path(), "chrome/Default/History"));
    assert!(!f.audit.path().exists());
}

#[test]
fn an_excluded_file_is_refused() {
    let f = fx();
    let items = find(&f.browsers, &[]);
    let policy = Policy::empty().with_tree(f.dir.path().join("chrome"));
    let report = clear(
        &["chrome/Default/cookies".to_string()],
        &items,
        &policy,
        &f.trash,
        &f.audit,
        false,
        &CancelToken::new(),
    )
    .unwrap();
    assert!(matches!(
        report.items[0].outcome,
        Outcome::RefusedBySafety { .. }
    ));
    assert!(exists(f.dir.path(), "chrome/Default/Network/Cookies"));
}

#[test]
fn recognizes_open_browsers_by_process_name() {
    let names = [
        "MSEDGE.EXE",
        "firefox",
        "msedgewebview2.exe",
        "chromedriver",
    ];
    assert_eq!(
        browsers::among(names.into_iter()),
        [Browser::Edge, Browser::Firefox]
    );
}
