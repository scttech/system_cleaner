//! Large files that have not changed in a long time.
//!
//! Finding is read-only, in folders the person chose, and skips the same places as the
//! duplicate finder. "Old" means neither modified nor created within the chosen time, so a
//! file that was only just downloaded or copied here is not called old because of the date
//! it carried with it. Last-opened times are not used: systems record them unreliably.
//!
//! Tidy never picks files to remove. The ones the person picks are re-checked as unchanged,
//! go through [`safety::authorize`] and are moved to the Trash, never deleted.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::audit::AuditLog;
use crate::clean::{audit_record, Disposer, ExecError};
use crate::dupes::{prepare_roots, walk::Walker, DupeError, DEFAULT_SKIP_DIRS};
use crate::inuse::{InUse, InUseChecker};
use crate::plan::{CleanReport, DeleteMode, ItemReport, Outcome, PlanPath};
use crate::platform;
use crate::safety::{self, Action, Intent, Policy, Refusal};
use crate::scan::{CancelToken, Progress, ProgressSink};

/// The `target_id` used in reports.
pub const REPORT_ID: &str = "old-files";

pub const DEFAULT_MIN_SIZE: u64 = 100 * 1024 * 1024;
pub const DEFAULT_MIN_AGE: Duration = Duration::from_secs(365 * 24 * 60 * 60);

#[derive(Debug, Clone)]
pub struct OldOptions {
    pub roots: Vec<PathBuf>,
    pub min_size: u64,
    /// Files modified or created more recently than this are left out.
    pub min_age: Duration,
    /// Directory names to skip below a root (case-insensitive). Dot folders are always
    /// skipped.
    pub skip_dir_names: Vec<String>,
}

impl OldOptions {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self {
            roots,
            min_size: DEFAULT_MIN_SIZE,
            min_age: DEFAULT_MIN_AGE,
            skip_dir_names: DEFAULT_SKIP_DIRS.iter().map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldFile {
    pub path: PlanPath,
    pub bytes: u64,
    /// When it was last modified or created, whichever is later (Unix seconds).
    pub changed_unix: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldResult {
    /// The folders that were searched. Removal is limited to these.
    pub roots: Vec<PlanPath>,
    /// Largest first.
    pub files: Vec<OldFile>,
    pub skipped_entries: u64,
}

impl OldResult {
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.bytes).sum()
    }
}

fn unix_secs(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// The later of the modification and creation times. `None` if there is no modification
/// time, in which case the file's age is unknown.
fn last_changed(md: &Metadata) -> Option<SystemTime> {
    let modified = md.modified().ok()?;
    Some(md.created().map_or(modified, |c| c.max(modified)))
}

/// Searches `options.roots`. Read-only. Use [`Policy::for_selected_roots`].
pub fn find(
    options: &OldOptions,
    policy: &Policy,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<OldResult, DupeError> {
    find_at(SystemTime::now(), options, policy, sink, cancel)
}

fn find_at(
    now: SystemTime,
    options: &OldOptions,
    policy: &Policy,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<OldResult, DupeError> {
    let roots = prepare_roots(&options.roots, policy)?;
    let walker = Walker {
        min_size: options.min_size.max(1),
        skip_dot_dirs: true,
        skip_repositories: false,
        skip_dirs: options
            .skip_dir_names
            .iter()
            .map(|s| s.to_lowercase())
            .collect(),
        ignore: None,
        ignore_endings: Vec::new(),
        policy,
        cancel,
        skipped: AtomicU64::new(0),
    };
    let mut files = Vec::new();
    for root in &roots {
        for e in walker.collect(root) {
            let changed = fs::symlink_metadata(&e.path)
                .ok()
                .and_then(|md| last_changed(&md));
            let Some(changed) = changed else { continue };
            // A time in the future gives no age, so the file is not called old.
            if now
                .duration_since(changed)
                .is_ok_and(|age| age >= options.min_age)
            {
                files.push(OldFile {
                    bytes: e.size,
                    changed_unix: unix_secs(changed),
                    path: e.path.into(),
                });
            }
        }
        sink.on_progress(&Progress {
            target_id: REPORT_ID,
            files_seen: files.len() as u64,
            bytes_found: files.iter().map(|f| f.bytes).sum(),
            current_path: root,
        });
    }
    if cancel.is_cancelled() {
        return Err(DupeError::Cancelled);
    }
    files.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.0.cmp(&b.path.0)));
    Ok(OldResult {
        roots: roots.into_iter().map(PlanPath::from).collect(),
        files,
        skipped_entries: walker.skipped.load(Ordering::Relaxed),
    })
}

/// How a removal is carried out.
#[derive(Debug, Clone, Copy)]
pub struct RemoveOptions {
    pub dry_run: bool,
    pub detect_in_use: bool,
}

/// Moves the chosen files to the Trash (or, for a dry run, reports what would happen).
/// Only files that are in `result` can be chosen; any other path is ignored.
#[allow(clippy::too_many_arguments)]
pub fn remove(
    result: &OldResult,
    chosen: &[PathBuf],
    policy: &Policy,
    disposer: &dyn Disposer,
    audit: &AuditLog,
    options: RemoveOptions,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<CleanReport, ExecError> {
    let roots: Vec<PathBuf> = result
        .roots
        .iter()
        .map(|p| p.0.clone())
        .filter(|r| safety::check_root(r, policy).is_ok())
        .collect();
    let in_use = options.detect_in_use.then(InUseChecker::new);
    let chosen: HashSet<&Path> = chosen.iter().map(PathBuf::as_path).collect();
    let mut report = CleanReport {
        dry_run: options.dry_run,
        ..Default::default()
    };
    let mut freed = 0;
    for file in result
        .files
        .iter()
        .filter(|f| chosen.contains(f.path.0.as_path()))
    {
        if cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let outcome = remove_one(
            file,
            &roots,
            policy,
            disposer,
            in_use.as_ref(),
            options.dry_run,
        );
        let item = ItemReport {
            target_id: REPORT_ID.into(),
            path: file.path.0.clone(),
            bytes: file.bytes,
            freed: if outcome == Outcome::Done {
                file.bytes
            } else {
                0
            },
            outcome,
        };
        freed += item.freed;
        let logged = if options.dry_run {
            Ok(())
        } else {
            audit.append(&audit_record(&item, Some(DeleteMode::Trash)))
        };
        report.items.push(item);
        sink.on_progress(&Progress {
            target_id: REPORT_ID,
            files_seen: report.items.len() as u64,
            bytes_found: freed,
            current_path: &file.path.0,
        });
        if let Err(source) = logged {
            return Err(ExecError::Audit {
                source,
                report: Box::new(report),
            });
        }
    }
    Ok(report)
}

fn remove_one(
    file: &OldFile,
    roots: &[PathBuf],
    policy: &Policy,
    disposer: &dyn Disposer,
    in_use: Option<&InUseChecker>,
    dry_run: bool,
) -> Outcome {
    let intent = Intent {
        action: Action::Trash,
        roots,
    };
    let authorized = match safety::authorize(&file.path.0, &intent, policy) {
        Ok(a) => a,
        Err(Refusal::NotFound) => return Outcome::Gone,
        Err(r) => {
            return Outcome::RefusedBySafety {
                reason: r.to_string(),
            }
        }
    };
    let Ok(md) = fs::symlink_metadata(authorized.path()) else {
        return Outcome::Gone;
    };
    if !md.is_file()
        || md.len() != file.bytes
        || last_changed(&md).map(unix_secs) != Some(file.changed_unix)
    {
        return Outcome::NoLongerEligible {
            reason: "the file changed since the search".into(),
        };
    }
    if in_use.is_some_and(|c| c.check(authorized.path()) == InUse::Yes) {
        return Outcome::SkippedInUse;
    }
    if dry_run {
        return Outcome::WouldClean;
    }
    match disposer.trash(&authorized) {
        Ok(()) => Outcome::Done,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Outcome::Gone,
        Err(e) if platform::is_lock_error(&e) => Outcome::SkippedInUse,
        Err(e) => Outcome::Error {
            message: e.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::safety::AuthorizedPath;
    use crate::scan::NullSink;
    use crate::testutil::write_file;

    #[derive(Default)]
    struct FakeTrash(Mutex<Vec<PathBuf>>);

    impl Disposer for FakeTrash {
        fn delete(&self, _: &AuthorizedPath) -> io::Result<()> {
            panic!("old files must never be permanently deleted");
        }
        fn trash(&self, p: &AuthorizedPath) -> io::Result<()> {
            self.0.lock().unwrap().push(p.path().to_path_buf());
            fs::remove_file(p.path())
        }
    }

    /// Searches as if it were `days_later` days from now, since a test cannot make a
    /// file's creation time older.
    fn search(root: &Path, days_later: u64) -> OldResult {
        let mut options = OldOptions::new(vec![root.to_path_buf()]);
        options.min_size = 100;
        find_at(
            SystemTime::now() + Duration::from_secs(days_later * 86400),
            &options,
            &Policy::empty(),
            &NullSink,
            &CancelToken::new(),
        )
        .unwrap()
    }

    fn names(r: &OldResult) -> Vec<String> {
        r.files
            .iter()
            .map(|f| f.path.0.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }

    fn run(r: &OldResult, chosen: &[PathBuf], dry_run: bool, dir: &Path) -> Vec<Outcome> {
        let audit = AuditLog::open(dir.join("audit.jsonl")).unwrap();
        remove(
            r,
            chosen,
            &Policy::empty(),
            &FakeTrash::default(),
            &audit,
            RemoveOptions {
                dry_run,
                detect_in_use: false,
            },
            &NullSink,
            &CancelToken::new(),
        )
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.outcome)
        .collect()
    }

    #[test]
    fn finds_large_old_files_biggest_first() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("a/medium.iso"), 500);
        write_file(&t.path().join("big.zip"), 900);
        write_file(&t.path().join("tiny.txt"), 10);
        write_file(&t.path().join("node_modules/dep.bin"), 900);
        write_file(&t.path().join(".hidden/state.bin"), 900);
        let r = search(t.path(), 400);
        assert_eq!(names(&r), ["big.zip", "medium.iso"]);
        assert_eq!(r.total_bytes(), 1400);
    }

    #[test]
    fn recent_files_are_not_old() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("new.zip"), 900);
        assert!(search(t.path(), 0).files.is_empty());
        assert!(search(t.path(), 300).files.is_empty());
    }

    #[test]
    fn an_old_date_on_a_newly_created_file_does_not_make_it_old() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("downloaded.zip");
        write_file(&p, 900);
        let long_ago = SystemTime::now() - Duration::from_secs(3 * 365 * 86400);
        fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        // Some file systems record no creation time, and some (in containers and CI) report
        // the modified date as the creation time. There is nothing to check on those, so
        // only run when the creation time is real: it must not have followed the old date.
        let created = fs::metadata(&p).unwrap().created();
        if created.is_ok_and(|c| c > long_ago + Duration::from_secs(365 * 86400)) {
            assert!(search(t.path(), 0).files.is_empty());
        }
    }

    #[test]
    fn only_chosen_files_are_moved_and_a_dry_run_moves_none() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("docs");
        write_file(&root.join("go.bin"), 900);
        write_file(&root.join("stay.bin"), 800);
        let r = search(&root, 400);
        let go = r.files[0].path.0.clone();
        let chosen = std::slice::from_ref(&go);

        assert_eq!(run(&r, chosen, true, t.path()), [Outcome::WouldClean]);
        assert!(go.exists());
        assert_eq!(run(&r, chosen, false, t.path()), [Outcome::Done]);
        assert!(!go.exists());
        assert!(root.join("stay.bin").exists());
    }

    #[test]
    fn a_file_that_changed_since_the_search_is_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("docs");
        write_file(&root.join("project.bin"), 900);
        let r = search(&root, 400);
        let p = r.files[0].path.0.clone();
        write_file(&p, 950);
        let got = run(&r, std::slice::from_ref(&p), false, t.path());
        assert!(matches!(got[0], Outcome::NoLongerEligible { .. }));
        assert!(p.exists());
    }

    #[test]
    fn paths_that_were_not_found_cannot_be_removed() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("docs");
        write_file(&root.join("found.bin"), 900);
        let outside = t.path().join("outside.bin");
        write_file(&outside, 900);
        let r = search(&root, 400);
        assert!(run(&r, std::slice::from_ref(&outside), false, t.path()).is_empty());
        assert!(outside.exists());

        // Even a tampered result cannot reach outside the searched folders.
        let mut forged = r.clone();
        forged.files[0].path = outside.clone().into();
        let got = run(&forged, std::slice::from_ref(&outside), false, t.path());
        assert!(matches!(got[0], Outcome::RefusedBySafety { .. }));
        assert!(outside.exists());
    }
}
