//! Append-only JSONL audit log of every action Tidy takes.
//!
//! Records contain paths and sizes, never file contents.

use crate::datadir::{DataDir, DataDirError};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::plan::DeleteMode;

#[derive(Debug, thiserror::Error)]
pub enum AuditError {
    #[error("audit log I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("audit record could not be serialized: {0}")]
    Json(#[from] serde_json::Error),
    #[error("could not determine the application data directory")]
    NoDataDir,
    #[error(transparent)]
    DataDir(#[from] DataDirError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    Scan,
    Delete,
    Trash,
    Disable,
    Enable,
    /// A dead startup entry was removed (after being backed up).
    StartupRemove,
    /// A removed startup entry was put back.
    StartupRestore,
    /// A registry key was removed (after being backed up).
    RegistryDelete,
    /// A registry key was restored from its backup.
    RegistryRestore,
    /// A browser that was only running in the background was stopped. `path` holds its name.
    StopBrowser,
    /// A system cleanup tool was run as administrator. `path` holds the command.
    SystemTool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOutcome {
    /// About to start something whose result is recorded separately.
    Started,
    Done,
    Skipped,
    Refused,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    /// RFC 3339, UTC.
    pub ts: String,
    pub action: AuditAction,
    /// Lossy text form, for reading. See `path_raw` for the exact path.
    pub path: String,
    /// Exact code units when the path is not valid Unicode (see `plan::path_serde`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_raw: Option<Vec<u32>>,
    pub bytes: u64,
    pub mode: Option<DeleteMode>,
    pub outcome: AuditOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl AuditRecord {
    /// A record stamped with the current time.
    pub fn new(
        action: AuditAction,
        path: &Path,
        bytes: u64,
        mode: Option<DeleteMode>,
        outcome: AuditOutcome,
    ) -> Self {
        Self {
            ts: OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_else(|_| "unknown".into()),
            action,
            path: path.to_string_lossy().into_owned(),
            path_raw: crate::plan::raw_units(path),
            bytes,
            mode,
            outcome,
            error: None,
        }
    }

    pub fn with_error(mut self, error: impl Into<String>) -> Self {
        self.error = Some(error.into());
        self
    }
}

#[derive(Debug, Clone)]
pub struct AuditLog {
    path: PathBuf,
}

impl AuditLog {
    /// The log at `path`. Nothing is created on disk until the first record is appended, so
    /// a dry run leaves no trace.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, AuditError> {
        Ok(Self { path: path.into() })
    }

    /// The log in Tidy's data folder. Fails if a chosen data folder is missing, so
    /// nothing is ever done that could not be recorded.
    pub fn open_default() -> Result<Self, AuditError> {
        Self::open(DataDir::system()?.available()?.join("audit.jsonl"))
    }

    pub fn default_path() -> Option<PathBuf> {
        crate::datadir::current().map(|d| d.join("audit.jsonl"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one record. Each call is a single `write` of one complete line, opened in
    /// append mode, so concurrent writers cannot interleave within a line.
    pub fn append(&self, record: &AuditRecord) -> Result<(), AuditError> {
        let mut line = serde_json::to_string(record)?;
        line.push('\n');
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        f.write_all(line.as_bytes())?;
        f.flush()?;
        Ok(())
    }

    /// Reads every well-formed record (for "View log"). Malformed lines, such as one
    /// truncated by a crash, are skipped rather than failing the whole read.
    pub fn read_all(&self) -> Result<Vec<AuditRecord>, AuditError> {
        let file = match fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for (n, line) in BufReader::new(file).lines().enumerate() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str(&line) {
                Ok(r) => out.push(r),
                Err(e) => tracing::warn!(line = n + 1, error = %e, "skipping malformed audit line"),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(path: &str, outcome: AuditOutcome) -> AuditRecord {
        AuditRecord::new(
            AuditAction::Trash,
            Path::new(path),
            42,
            Some(DeleteMode::Trash),
            outcome,
        )
    }

    #[test]
    fn appends_and_reads_back_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::open(dir.path().join("nested/audit.jsonl")).unwrap();
        log.append(&rec("a", AuditOutcome::Done)).unwrap();
        log.append(&rec("b", AuditOutcome::Skipped).with_error("in use"))
            .unwrap();
        let all = log.read_all().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].path, "a");
        assert_eq!(all[1].error.as_deref(), Some("in use"));
    }

    #[test]
    fn is_append_only_across_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("audit.jsonl");
        AuditLog::open(&p)
            .unwrap()
            .append(&rec("a", AuditOutcome::Done))
            .unwrap();
        AuditLog::open(&p)
            .unwrap()
            .append(&rec("b", AuditOutcome::Done))
            .unwrap();
        assert_eq!(AuditLog::open(&p).unwrap().read_all().unwrap().len(), 2);
    }

    #[test]
    fn one_json_object_per_line_with_expected_fields() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::open(dir.path().join("audit.jsonl")).unwrap();
        log.append(&rec("a", AuditOutcome::Done)).unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        assert_eq!(text.lines().count(), 1);
        let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(v["action"], "trash");
        assert_eq!(v["outcome"], "done");
        assert_eq!(v["bytes"], 42);
        assert!(v.get("error").is_none());
        assert!(OffsetDateTime::parse(v["ts"].as_str().unwrap(), &Rfc3339).is_ok());
    }

    #[test]
    fn skips_malformed_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::open(dir.path().join("audit.jsonl")).unwrap();
        log.append(&rec("a", AuditOutcome::Done)).unwrap();
        fs::write(
            log.path(),
            format!(
                "{}\n{{\"ts\":\"trunc\n\n",
                fs::read_to_string(log.path()).unwrap().trim()
            ),
        )
        .unwrap();
        log.append(&rec("b", AuditOutcome::Done)).unwrap();
        let all = log.read_all().unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn non_unicode_paths_keep_their_exact_form() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::open(dir.path().join("audit.jsonl")).unwrap();
        let odd = PathBuf::from("/base").join(crate::testutil::non_unicode_name());
        log.append(&AuditRecord::new(
            AuditAction::Trash,
            &odd,
            1,
            None,
            AuditOutcome::Done,
        ))
        .unwrap();
        let all = log.read_all().unwrap();
        assert!(all[0].path_raw.is_some());
        assert!(all[0].path.contains('\u{FFFD}'));
        // Ordinary paths omit the field entirely.
        log.append(&rec("plain", AuditOutcome::Done)).unwrap();
        let text = fs::read_to_string(log.path()).unwrap();
        assert_eq!(text.matches("path_raw").count(), 1);
    }

    #[test]
    fn opening_a_log_creates_nothing_until_the_first_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep/er/audit.jsonl");
        let log = AuditLog::open(&path).unwrap();
        assert!(!dir.path().join("deep").exists());
        log.append(&rec("a", AuditOutcome::Done)).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn missing_log_reads_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::open(dir.path().join("audit.jsonl")).unwrap();
        assert!(log.read_all().unwrap().is_empty());
    }
}
