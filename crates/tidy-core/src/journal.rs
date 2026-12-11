//! The change journal: one small file per reversible change Tidy has made, so that
//! `tidy undo <id>` can put it back. Records say what was changed and what it was
//! before; undoing refuses to touch anything that has changed since (see each kind's undo).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::plan::PlanPath;

pub const JOURNAL_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeKind {
    /// Registry keys removed after being backed up to `backup`.
    Registry { backup: PlanPath, keys: Vec<String> },
    /// A startup entry switched from `was_enabled` to `now_enabled`.
    Startup {
        entry_id: String,
        was_enabled: bool,
        now_enabled: bool,
    },
    /// A startup entry whose program was gone, removed. `saved` can recreate it.
    StartupRemoved {
        entry_id: String,
        saved: crate::startup::Saved,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub version: u32,
    pub id: String,
    /// RFC 3339, UTC.
    pub ts: String,
    pub description: String,
    #[serde(flatten)]
    pub kind: ChangeKind,
    /// Set once the change has been undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    #[error("change journal I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("change record is not valid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("no change with id '{0}'")]
    NotFound(String),
    #[error("could not determine the application data directory")]
    NoDataDir,
}

#[derive(Debug, Clone)]
pub struct Journal {
    dir: PathBuf,
}

fn now() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "unknown".into())
}

impl Journal {
    /// Nothing is created on disk until the first change is recorded.
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn open_default() -> Result<Self, JournalError> {
        Ok(Self::open(
            crate::datadir::current()
                .ok_or(JournalError::NoDataDir)?
                .join("changes"),
        ))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// A fresh id like `20261209T101500Z-1`, unique in this journal.
    pub fn new_id(&self) -> String {
        let stamp: String = now()
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == 'T')
            .take(15)
            .collect::<String>()
            + "Z";
        (1u32..)
            .map(|n| format!("{stamp}-{n}"))
            .find(|id| !self.path_of(id).exists())
            .expect("unbounded range")
    }

    fn path_of(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Records a change under `id` (from [`Journal::new_id`]). Never overwrites.
    pub fn record(
        &self,
        id: &str,
        description: impl Into<String>,
        kind: ChangeKind,
    ) -> Result<Change, JournalError> {
        let change = Change {
            version: JOURNAL_VERSION,
            id: id.to_string(),
            ts: now(),
            description: description.into(),
            kind,
            undone_at: None,
        };
        fs::create_dir_all(&self.dir)?;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.path_of(id))?;
        io::Write::write_all(&mut f, serde_json::to_string_pretty(&change)?.as_bytes())?;
        f.sync_all()?;
        Ok(change)
    }

    pub fn get(&self, id: &str) -> Result<Change, JournalError> {
        // An id is a file stem, never a path.
        if id.is_empty() || id.contains(['/', '\\', '.', '\0']) {
            return Err(JournalError::NotFound(id.into()));
        }
        match fs::read_to_string(self.path_of(id)) {
            Ok(t) => Ok(serde_json::from_str(&t)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(JournalError::NotFound(id.into())),
            Err(e) => Err(e.into()),
        }
    }

    /// All changes, oldest first. Unreadable files are skipped.
    pub fn list(&self) -> Result<Vec<Change>, JournalError> {
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return Ok(Vec::new());
        };
        let mut v: Vec<Change> = rd
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok())
            .collect();
        v.sort_by(|a, b| (&a.ts, &a.id).cmp(&(&b.ts, &b.id)));
        Ok(v)
    }

    pub fn mark_undone(&self, id: &str) -> Result<(), JournalError> {
        let mut c = self.get(id)?;
        c.undone_at = Some(now());
        self.replace(&c)
    }

    /// Points backups that were under `from` at the same place under `to`, after the data
    /// folder has been copied.
    pub(crate) fn rebase_backups(&self, from: &Path, to: &Path) -> Result<(), JournalError> {
        for mut c in self.list()? {
            if let ChangeKind::Registry { backup, .. } = &mut c.kind {
                if let Ok(rest) = backup.0.strip_prefix(from) {
                    backup.0 = to.join(rest);
                    self.replace(&c)?;
                }
            }
        }
        Ok(())
    }

    fn replace(&self, c: &Change) -> Result<(), JournalError> {
        let id = &c.id;
        let tmp = self.dir.join(format!("{id}.json.tmp"));
        fs::write(&tmp, serde_json::to_string_pretty(c)?)?;
        fs::rename(tmp, self.path_of(id))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn startup() -> ChangeKind {
        ChangeKind::Startup {
            entry_id: "autostart:a.desktop".into(),
            was_enabled: true,
            now_enabled: false,
        }
    }

    #[test]
    fn records_lists_and_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path().join("changes"));
        assert!(j.list().unwrap().is_empty());
        assert!(!j.dir().exists(), "opening creates nothing");
        let id = j.new_id();
        let c = j.record(&id, "disabled A", startup()).unwrap();
        assert_eq!(j.get(&id).unwrap(), c);
        let reg = ChangeKind::Registry {
            backup: PathBuf::from("b.json").into(),
            keys: vec!["x".into()],
        };
        let id2 = j.new_id();
        assert_ne!(id, id2);
        j.record(&id2, "removed", reg).unwrap();
        assert_eq!(j.list().unwrap().len(), 2);
    }

    #[test]
    fn never_overwrites_and_rejects_path_like_ids() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path());
        let id = j.new_id();
        j.record(&id, "one", startup()).unwrap();
        assert!(j.record(&id, "two", startup()).is_err());
        for bad in ["", "../x", "a/b", "a\\b", "a.b"] {
            assert!(
                matches!(j.get(bad), Err(JournalError::NotFound(_))),
                "{bad}"
            );
        }
        assert!(matches!(j.get("nope"), Err(JournalError::NotFound(_))));
    }

    #[test]
    fn mark_undone_is_persisted() {
        let d = tempfile::tempdir().unwrap();
        let j = Journal::open(d.path());
        let id = j.new_id();
        j.record(&id, "x", startup()).unwrap();
        assert!(j.get(&id).unwrap().undone_at.is_none());
        j.mark_undone(&id).unwrap();
        assert!(j.get(&id).unwrap().undone_at.is_some());
        assert_eq!(
            fs::read_dir(d.path()).unwrap().count(),
            1,
            "no temp file left"
        );
    }
}
