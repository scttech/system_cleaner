//! Opt-in registry cleanup, built to be undone.
//!
//! What it may touch is deliberately tiny: a single subkey directly under the *current
//! user's* `Uninstall` or `App Paths` key, and only when the report says its target no
//! longer exists. Machine-wide (HKLM) entries need administrator rights and Run/startup
//! entries belong to the startup manager, so neither is ever touched here.
//!
//! Order of events for a real run, with nothing deleted until the first four succeed:
//! 1. each key is authorized ([`authorize_key`]) and re-checked against the live registry;
//! 2. the whole key (values and subkeys) is read;
//! 3. a backup is written (`.json` for Tidy's undo, `.reg` for use without Tidy), synced and
//!    read back to verify;
//! 4. a change-journal record is created;
//! 5. only then are keys deleted, each one audited.
//!
//! Undo recreates a key only if it does not exist now: if anything has recreated or
//! changed it in the meantime, it is reported and left alone.

mod reg_file;
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};
use crate::insights::registry::{RefKind, RegistryReport};
use crate::journal::{Change, ChangeKind, Journal, JournalError};
use crate::scan::CancelToken;

pub use reg_file::to_reg_file;
#[cfg(windows)]
pub use windows::WinStore;

pub const BACKUP_VERSION: u32 = 1;

/// The only parents (under HKCU) whose direct children may be removed.
const ALLOWED_PARENTS: &[&str] = &[
    r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
    r"Software\Microsoft\Windows\CurrentVersion\App Paths",
];

fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueDump {
    pub name: String,
    /// Registry value type number (`REG_SZ` = 1, ...).
    pub vtype: u32,
    /// Raw data, hex encoded.
    pub data: String,
}

impl ValueDump {
    pub fn new(name: &str, vtype: u32, data: &[u8]) -> Self {
        Self {
            name: name.into(),
            vtype,
            data: hex_encode(data),
        }
    }
}

/// A registry key with everything beneath it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyDump {
    pub name: String,
    pub values: Vec<ValueDump>,
    pub subkeys: Vec<KeyDump>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyRefusal {
    #[error("not a key Tidy may remove: only a single entry directly under the current user's Uninstall or App Paths key")]
    NotAllowed,
    #[error("the key name is not valid")]
    BadName,
}

/// A key path (relative to `HKEY_CURRENT_USER`) that has passed [`authorize_key`]. Like
/// [`AuthorizedPath`](crate::safety::AuthorizedPath) it cannot be built any other way or
/// cloned, and every [`RegistryStore`] operation requires one.
#[derive(Debug)]
pub struct AuthorizedKey {
    path: String,
}

impl AuthorizedKey {
    pub fn path(&self) -> &str {
        &self.path
    }
}

fn authorize_in(allowed: &[&str], path: &str) -> Result<AuthorizedKey, KeyRefusal> {
    let (parent, name) = path.rsplit_once('\\').ok_or(KeyRefusal::NotAllowed)?;
    if !allowed.iter().any(|a| a.eq_ignore_ascii_case(parent)) {
        return Err(KeyRefusal::NotAllowed);
    }
    if name.is_empty() || name == "." || name == ".." || name.chars().any(|c| c.is_control()) {
        return Err(KeyRefusal::BadName);
    }
    Ok(AuthorizedKey { path: path.into() })
}

/// The registry's equivalent of `safety::authorize`.
pub fn authorize_key(path: &str) -> Result<AuthorizedKey, KeyRefusal> {
    authorize_in(ALLOWED_PARENTS, path)
}

/// Test hook: authorize under a scratch parent instead of the real ones.
#[cfg(all(test, windows))]
pub(crate) fn authorize_under(parent: &str, path: &str) -> Result<AuthorizedKey, KeyRefusal> {
    authorize_in(&[parent], path)
}

/// Reads and changes keys under `HKEY_CURRENT_USER`. There is no way to name a key without
/// authorizing it first.
pub trait RegistryStore {
    /// The key and everything beneath it, or `None` if it does not exist.
    fn read_tree(&self, key: &AuthorizedKey) -> io::Result<Option<KeyDump>>;
    fn delete_tree(&self, key: &AuthorizedKey) -> io::Result<()>;
    /// Creates the key from `dump`. Fails if it already exists; never overwrites.
    fn create_tree(&self, key: &AuthorizedKey, dump: &KeyDump) -> io::Result<()>;
}

/// A dangling registry entry that may be cleaned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// Key path relative to HKCU.
    pub key: String,
    pub name: String,
    pub kind: RefKind,
    pub points_to: String,
}

/// The part of a registry report that Tidy is allowed to clean. Everything else in the
/// report (HKLM, Run entries) stays report-only.
pub fn candidates(report: &RegistryReport) -> Vec<Candidate> {
    let mut seen = std::collections::HashSet::new();
    report
        .dangling
        .iter()
        .filter(|d| matches!(d.kind, RefKind::Uninstall | RefKind::AppPath))
        .filter_map(|d| {
            let (hive, rest) = d.location.split_once('\\')?;
            (hive.eq_ignore_ascii_case("HKCU")
                && authorize_key(rest).is_ok()
                && seen.insert(rest.to_lowercase()))
            .then(|| Candidate {
                key: rest.to_string(),
                name: d.name.clone(),
                kind: d.kind,
                points_to: d.points_to.clone(),
            })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyOutcome {
    WouldRemove,
    Removed,
    /// The target exists again, so the entry is no longer stale.
    NoLongerDangling,
    Gone,
    Refused(String),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyReport {
    pub key: String,
    pub name: String,
    pub outcome: KeyOutcome,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanReport {
    pub dry_run: bool,
    pub items: Vec<KeyReport>,
    /// The `.json` backup, when a real run made one.
    pub backup: Option<PathBuf>,
    /// The `.reg` copy of the backup.
    pub backup_reg: Option<PathBuf>,
    /// Id for `tidy undo`.
    pub change_id: Option<String>,
    pub cancelled: bool,
}

impl CleanReport {
    pub fn removed(&self) -> usize {
        self.count(|o| matches!(o, KeyOutcome::Removed))
    }
    pub fn would_remove(&self) -> usize {
        self.count(|o| matches!(o, KeyOutcome::WouldRemove))
    }
    fn count(&self, f: impl Fn(&KeyOutcome) -> bool) -> usize {
        self.items.iter().filter(|i| f(&i.outcome)).count()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("backup file is not valid: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error("the backup could not be written or verified, so nothing was removed: {0}")]
    Backup(String),
    #[error("the audit log could not be written, so the run was stopped: {source}")]
    Audit {
        source: AuditError,
        report: Box<CleanReport>,
    },
    #[error("that change has already been undone")]
    AlreadyUndone,
    #[error("that change is not a registry cleanup")]
    WrongKind,
}

/// Everything a run needs besides the candidates.
pub struct Env<'a> {
    pub store: &'a dyn RegistryStore,
    pub journal: &'a Journal,
    pub audit: &'a AuditLog,
    pub backups_dir: &'a Path,
}

#[derive(Debug, Serialize, Deserialize)]
struct BackupFile {
    version: u32,
    change_id: String,
    keys: Vec<BackedUpKey>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct BackedUpKey {
    /// Relative to HKCU.
    path: String,
    dump: KeyDump,
}

fn audit_entry(
    action: AuditAction,
    key: &str,
    outcome: AuditOutcome,
    err: Option<String>,
) -> AuditRecord {
    let r = AuditRecord::new(action, Path::new(&format!(r"HKCU\{key}")), 0, None, outcome);
    match err {
        Some(e) => r.with_error(e),
        None => r,
    }
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Removes the given stale keys, after backing them up. Dry run changes nothing and writes
/// nothing. `still_dangling` re-checks each key against the live registry just before use.
pub fn clean(
    env: &Env<'_>,
    candidates: &[Candidate],
    dry_run: bool,
    still_dangling: &dyn Fn(&Candidate) -> bool,
    cancel: &CancelToken,
) -> Result<CleanReport, RegistryError> {
    let mut report = CleanReport {
        dry_run,
        ..Default::default()
    };
    let mut keep: Vec<(usize, AuthorizedKey, KeyDump)> = Vec::new();
    for c in candidates {
        if cancel.is_cancelled() {
            report.cancelled = true;
            break;
        }
        let mut item = KeyReport {
            key: c.key.clone(),
            name: c.name.clone(),
            outcome: KeyOutcome::Gone,
        };
        match authorize_key(&c.key) {
            Err(e) => item.outcome = KeyOutcome::Refused(e.to_string()),
            Ok(k) => match env.store.read_tree(&k) {
                Err(e) => item.outcome = KeyOutcome::Error(e.to_string()),
                Ok(None) => {}
                Ok(Some(_)) if !still_dangling(c) => item.outcome = KeyOutcome::NoLongerDangling,
                Ok(Some(dump)) => {
                    item.outcome = if dry_run {
                        KeyOutcome::WouldRemove
                    } else {
                        KeyOutcome::Removed // provisional; set to the real result below
                    };
                    keep.push((report.items.len(), k, dump));
                }
            },
        }
        report.items.push(item);
    }
    if dry_run || keep.is_empty() || report.cancelled {
        if report.cancelled {
            // Nothing is removed on a cancelled run: no backup exists yet.
            for (i, _, _) in &keep {
                report.items[*i].outcome = KeyOutcome::Gone;
            }
        }
        return Ok(report);
    }

    // Steps 3 and 4: backup (verified), then journal. Any failure here removes nothing.
    let id = env.journal.new_id();
    let backup = BackupFile {
        version: BACKUP_VERSION,
        change_id: id.clone(),
        keys: keep
            .iter()
            .map(|(_, k, d)| BackedUpKey {
                path: k.path().to_string(),
                dump: d.clone(),
            })
            .collect(),
    };
    let json_path = env.backups_dir.join(format!("{id}.json"));
    let reg_path = env.backups_dir.join(format!("{id}.reg"));
    let fail = |e: &dyn std::fmt::Display| RegistryError::Backup(e.to_string());
    fs::create_dir_all(env.backups_dir).map_err(|e| fail(&e))?;
    write_synced(
        &json_path,
        serde_json::to_string_pretty(&backup)?.as_bytes(),
    )
    .map_err(|e| fail(&e))?;
    let pairs: Vec<(String, KeyDump)> = backup
        .keys
        .iter()
        .map(|k| (k.path.clone(), k.dump.clone()))
        .collect();
    write_synced(&reg_path, &to_reg_file(&pairs)).map_err(|e| fail(&e))?;
    let back: BackupFile = serde_json::from_slice(&fs::read(&json_path).map_err(|e| fail(&e))?)
        .map_err(|e| fail(&e))?;
    if back.keys != backup.keys {
        return Err(RegistryError::Backup(
            "the backup did not read back identically".into(),
        ));
    }
    env.journal.record(
        &id,
        format!("Removed {} stale registry entries", keep.len()),
        ChangeKind::Registry {
            backup: json_path.clone().into(),
            keys: keep.iter().map(|(_, k, _)| k.path().to_string()).collect(),
        },
    )?;
    report.backup = Some(json_path);
    report.backup_reg = Some(reg_path);
    report.change_id = Some(id);

    // Step 5: delete, auditing each key.
    for (i, key, _) in keep {
        let (outcome, audit_outcome, err) = match env.store.delete_tree(&key) {
            Ok(()) => (KeyOutcome::Removed, AuditOutcome::Done, None),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (
                KeyOutcome::Gone,
                AuditOutcome::Skipped,
                Some("already gone".to_string()),
            ),
            Err(e) => (
                KeyOutcome::Error(e.to_string()),
                AuditOutcome::Error,
                Some(e.to_string()),
            ),
        };
        report.items[i].outcome = outcome;
        if let Err(source) = env.audit.append(&audit_entry(
            AuditAction::RegistryDelete,
            key.path(),
            audit_outcome,
            err,
        )) {
            return Err(RegistryError::Audit {
                source,
                report: Box::new(report),
            });
        }
    }
    Ok(report)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreOutcome {
    Restored,
    WouldRestore,
    /// The key exists now, so something has recreated or changed it since. Left alone.
    AlreadyPresent,
    Refused(String),
    Error(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoReport {
    pub dry_run: bool,
    pub items: Vec<(String, RestoreOutcome)>,
}

impl UndoReport {
    /// True when every key is back (or was never missing).
    pub fn complete(&self) -> bool {
        self.items
            .iter()
            .all(|(_, o)| matches!(o, RestoreOutcome::Restored | RestoreOutcome::WouldRestore))
    }
}

/// Puts back what a registry cleanup removed. A key that exists now is never overwritten.
pub fn undo(
    store: &dyn RegistryStore,
    journal: &Journal,
    audit: &AuditLog,
    change: &Change,
    dry_run: bool,
) -> Result<UndoReport, RegistryError> {
    if change.undone_at.is_some() {
        return Err(RegistryError::AlreadyUndone);
    }
    let ChangeKind::Registry { backup, .. } = &change.kind else {
        return Err(RegistryError::WrongKind);
    };
    let file: BackupFile = serde_json::from_slice(&fs::read(&backup.0)?)?;
    if file.version != BACKUP_VERSION {
        return Err(RegistryError::Backup(format!(
            "unsupported backup version {}",
            file.version
        )));
    }
    let mut report = UndoReport {
        dry_run,
        ..Default::default()
    };
    for entry in &file.keys {
        // The backup file is just data: its paths are authorized like any other.
        let outcome = match authorize_key(&entry.path) {
            Err(e) => RestoreOutcome::Refused(e.to_string()),
            Ok(key) => match store.read_tree(&key) {
                Err(e) => RestoreOutcome::Error(e.to_string()),
                Ok(Some(_)) => RestoreOutcome::AlreadyPresent,
                Ok(None) if dry_run => RestoreOutcome::WouldRestore,
                Ok(None) => match restore_one(store, &key, &entry.dump) {
                    Ok(()) => RestoreOutcome::Restored,
                    Err(e) => RestoreOutcome::Error(e.to_string()),
                },
            },
        };
        if !dry_run {
            let (ao, err) = match &outcome {
                RestoreOutcome::Restored => (AuditOutcome::Done, None),
                RestoreOutcome::AlreadyPresent => {
                    (AuditOutcome::Skipped, Some("exists now".to_string()))
                }
                RestoreOutcome::Refused(r) => (AuditOutcome::Refused, Some(r.clone())),
                RestoreOutcome::Error(e) => (AuditOutcome::Error, Some(e.clone())),
                RestoreOutcome::WouldRestore => (AuditOutcome::Skipped, None),
            };
            audit
                .append(&audit_entry(
                    AuditAction::RegistryRestore,
                    &entry.path,
                    ao,
                    err,
                ))
                .map_err(|source| RegistryError::Audit {
                    source,
                    report: Box::default(),
                })?;
        }
        report.items.push((entry.path.clone(), outcome));
    }
    if !dry_run && report.complete() {
        journal.mark_undone(&change.id)?;
    }
    Ok(report)
}

fn restore_one(store: &dyn RegistryStore, key: &AuthorizedKey, dump: &KeyDump) -> io::Result<()> {
    store.create_tree(key, dump)?;
    // Trust, but verify: what is there now must be exactly what was backed up.
    match store.read_tree(key)? {
        Some(now) if &now == dump => Ok(()),
        _ => Err(io::Error::other(
            "the restored key does not match its backup",
        )),
    }
}
