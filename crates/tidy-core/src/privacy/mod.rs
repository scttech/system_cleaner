//! Clearing browser cookies and history, when the person asks.
//!
//! Nothing is chosen for them, and nothing here is part of a scan or a scheduled run. Only
//! the files named in [`files`] are ever candidates, so saved passwords, bookmarks,
//! autofill and extensions are out of reach. A browser that is running is left alone (Tidy
//! never closes it, except [`stop_browser`] for one that has no window). Everything goes through [`safety::authorize`] and is moved to the
//! Trash, never deleted.
//!
//! The files are never opened.

mod browsers;
mod stop;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::PathBuf;

use serde::Serialize;

use crate::audit::AuditLog;
use crate::clean::{audit_record, Disposer, ExecError};
use crate::plan::{CleanReport, DeleteMode, ItemReport, Outcome};
use crate::safety::{self, Action, Intent, Policy, Refusal};
use crate::scan::CancelToken;

pub use browsers::{installed, running, Browser, BrowserDir};
pub use stop::{background_only, stop as stop_browser, StopError};

/// The `target_id` used in reports.
pub const REPORT_ID: &str = "privacy";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Cookies,
    History,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Cookies, Kind::History];

    fn id(self) -> &'static str {
        match self {
            Kind::Cookies => "cookies",
            Kind::History => "history",
        }
    }
}

/// The files that make up one kind of data, relative to a profile folder.
///
/// Firefox history is deliberately absent: it shares a file with the bookmarks.
pub fn files(browser: Browser, kind: Kind) -> &'static [&'static str] {
    match (browser, kind) {
        (Browser::Firefox, Kind::Cookies) => {
            &["cookies.sqlite", "cookies.sqlite-wal", "cookies.sqlite-shm"]
        }
        (Browser::Firefox, Kind::History) => &[],
        (_, Kind::Cookies) => &[
            "Network/Cookies",
            "Network/Cookies-journal",
            // Where older versions kept them.
            "Cookies",
            "Cookies-journal",
        ],
        (_, Kind::History) => &[
            "History",
            "History-journal",
            "History Provider Cache",
            "Visited Links",
            "Top Sites",
            "Top Sites-journal",
            "Shortcuts",
            "Shortcuts-journal",
            "Network Action Predictor",
            "Network Action Predictor-journal",
        ],
    }
}

/// One kind of data in one browser profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    /// Used to ask for this item to be cleared, for example `chrome/Default/cookies`.
    pub id: String,
    pub browser: Browser,
    pub browser_name: &'static str,
    pub profile: String,
    pub kind: Kind,
    pub bytes: u64,
    /// The browser is open, so this cannot be cleared yet.
    pub running: bool,
    #[serde(skip)]
    root: PathBuf,
    #[serde(skip)]
    paths: Vec<PathBuf>,
}

/// What there is to clear.
pub fn find(dirs: &[BrowserDir], running: &[Browser]) -> Vec<Item> {
    let mut out = Vec::new();
    for dir in dirs {
        for (profile, folder) in browsers::profiles(dir) {
            for kind in Kind::ALL {
                let mut bytes = 0;
                let mut paths = Vec::new();
                for name in files(dir.browser, kind) {
                    let path = name.split('/').fold(folder.clone(), |p, part| p.join(part));
                    match fs::symlink_metadata(&path) {
                        Ok(m) if m.is_file() => {
                            bytes += m.len();
                            paths.push(path);
                        }
                        _ => {}
                    }
                }
                if !paths.is_empty() {
                    out.push(Item {
                        id: format!("{}/{profile}/{}", dir.browser.id(), kind.id()),
                        browser: dir.browser,
                        browser_name: dir.browser.name(),
                        profile: profile.clone(),
                        kind,
                        bytes,
                        running: running.contains(&dir.browser),
                        root: dir.root.clone(),
                        paths,
                    });
                }
            }
        }
    }
    out
}

/// Moves the files of the chosen items to the Trash (or, for a dry run, reports what would
/// happen). The report has one entry per file. Ids that match nothing are ignored.
pub fn clear(
    ids: &[String],
    items: &[Item],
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
    for item in items.iter().filter(|i| ids.contains(&i.id)) {
        for path in &item.paths {
            if cancel.is_cancelled() {
                report.cancelled = true;
                return Ok(report);
            }
            let done = one(item, path.clone(), policy, disposer, dry_run);
            let logged = if dry_run {
                Ok(())
            } else {
                audit.append(&audit_record(&done, Some(DeleteMode::Trash)))
            };
            report.items.push(done);
            if let Err(source) = logged {
                return Err(ExecError::Audit {
                    source,
                    report: Box::new(report),
                });
            }
        }
    }
    Ok(report)
}

fn one(
    item: &Item,
    path: PathBuf,
    policy: &Policy,
    disposer: &dyn Disposer,
    dry_run: bool,
) -> ItemReport {
    let bytes = fs::symlink_metadata(&path).map(|m| m.len()).unwrap_or(0);
    let outcome = if item.running {
        Outcome::SkippedInUse
    } else {
        let roots = [item.root.clone()];
        let intent = Intent {
            action: Action::Trash,
            roots: &roots,
        };
        match safety::authorize(&path, &intent, policy) {
            Err(Refusal::NotFound) => Outcome::Gone,
            Err(r) => Outcome::RefusedBySafety {
                reason: r.to_string(),
            },
            Ok(a) if !a.path().is_file() => Outcome::NoLongerEligible {
                reason: "it is not a file".into(),
            },
            Ok(_) if dry_run => Outcome::WouldClean,
            Ok(a) => match disposer.trash(&a) {
                Ok(()) => Outcome::Done,
                Err(e) if e.kind() == io::ErrorKind::NotFound => Outcome::Gone,
                Err(e) => Outcome::Error {
                    message: e.to_string(),
                },
            },
        }
    };
    let freed = if outcome == Outcome::Done { bytes } else { 0 };
    ItemReport {
        target_id: REPORT_ID.into(),
        path,
        bytes,
        freed,
        outcome,
    }
}
