//! Local crash reports. If Tidy panics, a small report is written to its own data folder so
//! the next launch can mention it. Nothing is ever sent anywhere.
//!
//! Dismissing a report renames it rather than deleting it, and only the two most recent are
//! kept (the pending one and the one dismissed last).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrashReport {
    /// RFC 3339, UTC.
    pub time: String,
    pub version: String,
    pub os: String,
    pub message: String,
    /// Source file and line, if known.
    pub location: Option<String>,
}

impl CrashReport {
    pub fn new(message: impl Into<String>, location: Option<String>) -> Self {
        Self {
            time: OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_else(|_| "unknown".into()),
            version: crate::VERSION.to_string(),
            os: std::env::consts::OS.to_string(),
            message: message.into(),
            location,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrashStore {
    path: PathBuf,
}

impl CrashStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// `crash.json` in the OS application-data directory.
    pub fn open_default() -> Option<Self> {
        dirs::data_dir().map(|d| Self::open(d.join("Tidy").join("crash.json")))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where a dismissed report is kept.
    pub fn dismissed_path(&self) -> PathBuf {
        self.path.with_file_name("crash-previous.json")
    }

    pub fn record(&self, report: &CrashReport) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(&self.path, serde_json::to_string_pretty(report)?)
    }

    /// The report that has not been dismissed yet. An unreadable file counts as none.
    pub fn pending(&self) -> Option<CrashReport> {
        let text = fs::read_to_string(&self.path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn dismiss(&self) -> io::Result<()> {
        match fs::rename(&self.path, self.dismissed_path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// Records every panic in `store`, then runs whatever hook was there before (which prints
/// the usual message).
pub fn install_hook(store: CrashStore) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = panic_message(info.payload());
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()));
        tracing::error!(%message, ?location, "panic");
        // Nothing useful can be done if writing fails while already crashing.
        let _ = store.record(&CrashReport::new(message, location));
        previous(info);
    }));
}

/// The text of a panic payload.
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, CrashStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = CrashStore::open(dir.path().join("sub").join("crash.json"));
        (dir, store)
    }

    #[test]
    fn nothing_is_pending_until_something_is_recorded() {
        let (_dir, s) = store();
        assert_eq!(s.pending(), None);
        s.dismiss().unwrap();
    }

    #[test]
    fn a_recorded_report_stays_pending_until_dismissed() {
        let (_dir, s) = store();
        let r = CrashReport::new("boom", Some("src/x.rs:3".into()));
        s.record(&r).unwrap();
        assert_eq!(s.pending(), Some(r.clone()));
        assert_eq!(s.pending(), Some(r), "reading does not consume it");
        s.dismiss().unwrap();
        assert_eq!(s.pending(), None);
        assert!(s.dismissed_path().exists(), "kept for a bug report");
    }

    #[test]
    fn a_later_crash_replaces_the_dismissed_one() {
        let (_dir, s) = store();
        for m in ["first", "second"] {
            s.record(&CrashReport::new(m, None)).unwrap();
            s.dismiss().unwrap();
        }
        let kept = fs::read_to_string(s.dismissed_path()).unwrap();
        assert!(kept.contains("second") && !kept.contains("first"));
    }

    #[test]
    fn a_damaged_file_is_ignored() {
        let (_dir, s) = store();
        fs::create_dir_all(s.path().parent().unwrap()).unwrap();
        fs::write(s.path(), "{not json").unwrap();
        assert_eq!(s.pending(), None);
    }

    #[test]
    fn panic_payloads_of_both_string_kinds_are_read() {
        assert_eq!(panic_message(&"literal"), "literal");
        assert_eq!(panic_message(&String::from("owned")), "owned");
        assert_eq!(panic_message(&42_u8), "unknown error");
    }
}
