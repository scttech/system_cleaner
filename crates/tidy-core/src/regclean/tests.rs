use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use crate::insights::registry::{DanglingRef, RegistryReport};

const UNINST: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const APPP: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";

#[derive(Default)]
struct Fake {
    keys: RefCell<HashMap<String, KeyDump>>,
    fail_delete: bool,
}

impl Fake {
    fn put(&self, path: &str, dump: KeyDump) {
        self.keys.borrow_mut().insert(path.to_lowercase(), dump);
    }
    fn has(&self, path: &str) -> bool {
        self.keys.borrow().contains_key(&path.to_lowercase())
    }
}

impl RegistryStore for Fake {
    fn read_tree(&self, k: &AuthorizedKey) -> io::Result<Option<KeyDump>> {
        Ok(self.keys.borrow().get(&k.path().to_lowercase()).cloned())
    }
    fn delete_tree(&self, k: &AuthorizedKey) -> io::Result<()> {
        if self.fail_delete {
            return Err(io::Error::other("access denied"));
        }
        self.keys.borrow_mut().remove(&k.path().to_lowercase());
        Ok(())
    }
    fn create_tree(&self, k: &AuthorizedKey, d: &KeyDump) -> io::Result<()> {
        let mut m = self.keys.borrow_mut();
        let p = k.path().to_lowercase();
        if m.contains_key(&p) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"));
        }
        m.insert(p, d.clone());
        Ok(())
    }
}

fn dump(name: &str) -> KeyDump {
    KeyDump {
        name: name.into(),
        values: vec![
            ValueDump::new("DisplayName", 1, "Old App\0".as_bytes()),
            ValueDump::new("", 3, &[1, 2, 255]),
            ValueDump::new("N", 4, &7u32.to_le_bytes()),
        ],
        subkeys: vec![KeyDump {
            name: "child".into(),
            values: vec![ValueDump::new("x", 1, b"y")],
            subkeys: vec![],
        }],
    }
}

fn cand(parent: &str, name: &str) -> Candidate {
    Candidate {
        key: format!(r"{parent}\{name}"),
        name: name.into(),
        kind: if parent == UNINST {
            RefKind::Uninstall
        } else {
            RefKind::AppPath
        },
        points_to: r"C:\Gone".into(),
    }
}

struct Fx {
    d: tempfile::TempDir,
    store: Fake,
    journal: Journal,
    audit: AuditLog,
}

fn fx() -> Fx {
    let d = tempfile::tempdir().unwrap();
    let journal = Journal::open(d.path().join("changes"));
    let audit = AuditLog::open(d.path().join("audit.jsonl")).unwrap();
    Fx {
        d,
        store: Fake::default(),
        journal,
        audit,
    }
}

impl Fx {
    fn env(&self) -> Env<'_> {
        // `backups_dir` is leaked-free: it lives in the temp dir path stored in `self.d`.
        Env {
            store: &self.store,
            journal: &self.journal,
            audit: &self.audit,
            backups_dir: Box::leak(self.d.path().join("backups").into_boxed_path()),
        }
    }
    fn run(&self, c: &[Candidate], dry: bool) -> Result<CleanReport, RegistryError> {
        clean(&self.env(), c, dry, &|_| true, &CancelToken::new())
    }
}

#[test]
fn only_direct_children_of_the_two_allowed_keys_are_authorized() {
    assert!(authorize_key(&format!(r"{UNINST}\Old App")).is_ok());
    assert!(authorize_key(&format!(r"{APPP}\old.exe")).is_ok());
    assert!(
        authorize_key(&format!(r"{}\Old", UNINST.to_uppercase())).is_ok(),
        "case-insensitive"
    );
    for bad in [
        UNINST,                                       // the parent itself
        r"SOFTWARE\Microsoft\Windows\CurrentVersion", // too high
        &format!(r"{UNINST}\a\b"),                    // a grandchild
        &format!(r"{UNINST}\"),                       // empty name
        &format!(r"{UNINST}\.."),
        &format!(r"{UNINST}\x{}", '\u{7}'),
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run\Evil",
        r"Software\Classes\CLSID\{x}",
        "",
        "plain",
    ] {
        assert!(authorize_key(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn only_hkcu_uninstall_and_app_paths_entries_are_candidates() {
    let d = |kind, loc: String| DanglingRef {
        kind,
        location: loc,
        name: "n".into(),
        points_to: "p".into(),
    };
    let report = RegistryReport {
        entries_checked: 9,
        dangling: vec![
            d(RefKind::Uninstall, format!(r"HKCU\{UNINST}\A")),
            d(RefKind::Uninstall, format!(r"HKCU\{UNINST}\A")), // duplicate
            d(RefKind::AppPath, format!(r"hkcu\{APPP}\b.exe")),
            d(RefKind::Uninstall, format!(r"HKLM\{UNINST}\M")), // machine-wide
            d(
                RefKind::Startup,
                r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Run".into(),
            ),
            d(RefKind::Uninstall, r"HKCU\SOFTWARE\Elsewhere\X".into()),
        ],
        approx_bytes: 0,
        note: String::new(),
    };
    let c = candidates(&report);
    assert_eq!(c.len(), 2);
    assert!(c.iter().all(|c| !c.key.starts_with("HK")));
}

#[test]
fn dry_run_changes_and_writes_nothing() {
    let f = fx();
    let c = cand(UNINST, "Old");
    f.store.put(&c.key, dump("Old"));
    let r = f.run(std::slice::from_ref(&c), true).unwrap();
    assert!(r.dry_run && r.would_remove() == 1 && r.backup.is_none() && r.change_id.is_none());
    assert!(f.store.has(&c.key));
    assert!(!f.d.path().join("backups").exists() && !f.d.path().join("changes").exists());
    assert!(!f.audit.path().exists());
}

#[test]
fn real_run_backs_up_journals_audits_then_deletes() {
    let f = fx();
    let (a, b) = (cand(UNINST, "A"), cand(APPP, "b.exe"));
    f.store.put(&a.key, dump("A"));
    f.store.put(&b.key, dump("b.exe"));
    let r = f.run(&[a.clone(), b.clone()], false).unwrap();
    assert_eq!(r.removed(), 2);
    assert!(!f.store.has(&a.key) && !f.store.has(&b.key));
    let json = r.backup.clone().unwrap();
    let reg = r.backup_reg.clone().unwrap();
    assert!(json.is_file() && reg.is_file());
    let id = r.change_id.clone().unwrap();
    let ch = f.journal.get(&id).unwrap();
    assert!(matches!(ch.kind, ChangeKind::Registry { ref keys, .. } if keys.len() == 2));
    let log = f.audit.read_all().unwrap();
    assert_eq!(log.len(), 2);
    assert!(log
        .iter()
        .all(|l| l.action == AuditAction::RegistryDelete && l.outcome == AuditOutcome::Done));
    assert!(log[0].path.starts_with(r"HKCU\"));
}

#[test]
fn the_reg_file_is_a_complete_utf16_export() {
    let bytes = to_reg_file(&[(format!(r"{UNINST}\A"), dump("A"))]);
    assert_eq!(&bytes[..2], &[0xFF, 0xFE]);
    let units: Vec<u16> = bytes[2..]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let text = String::from_utf16(&units).unwrap();
    assert!(text.starts_with("Windows Registry Editor Version 5.00\r\n"));
    assert!(text.contains(&format!("[HKEY_CURRENT_USER\\{UNINST}\\A]")));
    assert!(text.contains(&format!("[HKEY_CURRENT_USER\\{UNINST}\\A\\child]")));
    assert!(text.contains("\"DisplayName\"=hex(1):4f,6c,64"), "{text}");
    assert!(text.contains("@=hex:01,02,ff"));
    assert!(text.contains("\"N\"=hex(4):07,00,00,00"));
}

#[test]
fn a_stale_entry_that_came_back_is_left_alone() {
    let f = fx();
    let c = cand(UNINST, "Back");
    f.store.put(&c.key, dump("Back"));
    let r = clean(
        &f.env(),
        std::slice::from_ref(&c),
        false,
        &|_| false,
        &CancelToken::new(),
    )
    .unwrap();
    assert_eq!(r.items[0].outcome, KeyOutcome::NoLongerDangling);
    assert!(f.store.has(&c.key) && r.backup.is_none());
}

#[test]
fn missing_and_unauthorized_keys_are_reported_not_touched() {
    let f = fx();
    let gone = cand(UNINST, "Gone");
    let evil = Candidate {
        key: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run".into(),
        ..cand(UNINST, "x")
    };
    f.store.put(&evil.key, dump("Run"));
    let r = f.run(&[gone, evil.clone()], false).unwrap();
    assert_eq!(r.items[0].outcome, KeyOutcome::Gone);
    assert!(matches!(r.items[1].outcome, KeyOutcome::Refused(_)));
    assert!(f.store.has(&evil.key));
    assert!(
        r.change_id.is_none(),
        "nothing to remove means no backup or journal entry"
    );
}

#[test]
fn if_the_backup_cannot_be_written_nothing_is_removed() {
    let f = fx();
    let c = cand(UNINST, "Keep");
    f.store.put(&c.key, dump("Keep"));
    std::fs::write(f.d.path().join("backups"), b"a file, not a folder").unwrap();
    let e = f.run(std::slice::from_ref(&c), false).unwrap_err();
    assert!(matches!(e, RegistryError::Backup(_)), "{e}");
    assert!(f.store.has(&c.key));
    assert!(f.journal.list().unwrap().is_empty());
}

#[test]
fn delete_errors_are_reported_per_key_and_the_backup_still_exists() {
    let mut f = fx();
    f.store = Fake {
        fail_delete: true,
        ..Default::default()
    };
    let c = cand(UNINST, "Locked");
    f.store.put(&c.key, dump("Locked"));
    let r = f.run(std::slice::from_ref(&c), false).unwrap();
    assert!(matches!(r.items[0].outcome, KeyOutcome::Error(_)));
    assert!(f.store.has(&c.key));
    assert!(r.backup.unwrap().is_file());
    assert_eq!(f.audit.read_all().unwrap()[0].outcome, AuditOutcome::Error);
}

#[test]
fn cancelling_before_the_run_removes_nothing() {
    let f = fx();
    let c = cand(UNINST, "A");
    f.store.put(&c.key, dump("A"));
    let t = CancelToken::new();
    t.cancel();
    let r = clean(&f.env(), std::slice::from_ref(&c), false, &|_| true, &t).unwrap();
    assert!(r.cancelled && r.items.is_empty() && f.store.has(&c.key));
}

fn cleaned(f: &Fx, names: &[&str]) -> (Vec<Candidate>, Change) {
    let cs: Vec<_> = names.iter().map(|n| cand(UNINST, n)).collect();
    for c in &cs {
        f.store.put(&c.key, dump(&c.name));
    }
    let r = f.run(&cs, false).unwrap();
    (cs, f.journal.get(&r.change_id.unwrap()).unwrap())
}

#[test]
fn undo_restores_exactly_what_was_removed() {
    let f = fx();
    let (cs, ch) = cleaned(&f, &["A", "B"]);
    let dry = undo(&f.store, &f.journal, &f.audit, &ch, true).unwrap();
    assert!(dry.dry_run && !f.store.has(&cs[0].key));
    let r = undo(&f.store, &f.journal, &f.audit, &ch, false).unwrap();
    assert!(r.complete());
    for c in &cs {
        assert_eq!(f.store.keys.borrow()[&c.key.to_lowercase()], dump(&c.name));
    }
    assert!(f.journal.get(&ch.id).unwrap().undone_at.is_some());
    let log = f.audit.read_all().unwrap();
    assert_eq!(
        log.iter()
            .filter(|l| l.action == AuditAction::RegistryRestore)
            .count(),
        2
    );
}

#[test]
fn undo_never_overwrites_a_key_that_exists_again() {
    let f = fx();
    let (cs, ch) = cleaned(&f, &["A", "B"]);
    let newer = KeyDump {
        values: vec![ValueDump::new("DisplayName", 1, b"reinstalled\0")],
        ..dump("A")
    };
    f.store.put(&cs[0].key, newer.clone());
    let r = undo(&f.store, &f.journal, &f.audit, &ch, false).unwrap();
    assert_eq!(r.items[0].1, RestoreOutcome::AlreadyPresent);
    assert_eq!(r.items[1].1, RestoreOutcome::Restored);
    assert_eq!(
        f.store.keys.borrow()[&cs[0].key.to_lowercase()],
        newer,
        "newer key untouched"
    );
    assert!(!r.complete());
    assert!(
        f.journal.get(&ch.id).unwrap().undone_at.is_none(),
        "stays open"
    );
}

#[test]
fn undo_twice_and_wrong_kind_are_errors() {
    let f = fx();
    let (_, ch) = cleaned(&f, &["A"]);
    undo(&f.store, &f.journal, &f.audit, &ch, false).unwrap();
    let again = f.journal.get(&ch.id).unwrap();
    assert!(matches!(
        undo(&f.store, &f.journal, &f.audit, &again, false),
        Err(RegistryError::AlreadyUndone)
    ));
    let other = Change {
        kind: ChangeKind::Startup {
            entry_id: "x".into(),
            was_enabled: true,
            now_enabled: false,
        },
        undone_at: None,
        ..ch
    };
    assert!(matches!(
        undo(&f.store, &f.journal, &f.audit, &other, false),
        Err(RegistryError::WrongKind)
    ));
}

#[test]
fn a_tampered_backup_cannot_write_outside_the_allowed_keys() {
    let f = fx();
    let (_, ch) = cleaned(&f, &["A"]);
    let ChangeKind::Registry { backup, .. } = &ch.kind else {
        unreachable!()
    };
    let json = |s: &str| s.replace('\\', "\\\\"); // JSON doubles backslashes
    let original = json(&format!(r"{UNINST}\A"));
    let evil = json(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run\Evil");
    let text = std::fs::read_to_string(&backup.0).unwrap();
    assert!(text.contains(&original), "test must really tamper");
    let text = text.replace(&original, &evil);
    std::fs::write(&backup.0, text).unwrap();
    let r = undo(&f.store, &f.journal, &f.audit, &ch, false).unwrap();
    assert!(matches!(r.items[0].1, RestoreOutcome::Refused(_)));
    assert!(f.store.keys.borrow().is_empty());
}

#[test]
fn hex_round_trips() {
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(hex_decode(&hex_encode(&all)).unwrap(), all);
    assert!(hex_decode("abc").is_none() && hex_decode("zz").is_none());
}

/// Real registry, but only under a throwaway HKCU key that the test creates and removes.
/// Run explicitly: `cargo test -p tidy-core regclean -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "writes and removes a scratch key under HKCU"]
fn real_registry_round_trip_under_a_scratch_key() {
    use winreg::enums::*;
    use winreg::{RegKey, RegValue};
    let parent = format!(r"Software\TidyScratchRegClean{}", std::process::id());
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (p, _) = hkcu.create_subkey(format!(r"{parent}\Victim")).unwrap();
    p.set_value("DisplayName", &"Scratch App").unwrap();
    p.set_value("Num", &42u32).unwrap();
    p.set_raw_value(
        "Bin",
        &RegValue {
            bytes: vec![0, 1, 2, 255].into(),
            vtype: REG_BINARY,
        },
    )
    .unwrap();
    p.set_value("", &"default").unwrap();
    let (c, _) = p.create_subkey("Child").unwrap();
    c.set_value("Deep", &"yes").unwrap();

    let result = std::panic::catch_unwind(|| {
        let key = authorize_under(&parent, &format!(r"{parent}\Victim")).unwrap();
        let store = WinStore;
        let before = store.read_tree(&key).unwrap().unwrap();
        assert_eq!(before.values.len(), 4);
        assert_eq!(before.subkeys.len(), 1);
        store.delete_tree(&key).unwrap();
        assert!(store.read_tree(&key).unwrap().is_none());
        restore_one(&store, &key, &before).unwrap();
        assert_eq!(store.read_tree(&key).unwrap().unwrap(), before);
        assert!(
            store.create_tree(&key, &before).is_err(),
            "never overwrites"
        );
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let k = hkcu.open_subkey(format!(r"{parent}\Victim")).unwrap();
        assert_eq!(k.get_value::<u32, _>("Num").unwrap(), 42);
        assert_eq!(k.get_value::<String, _>("").unwrap(), "default");
    });
    let _ = hkcu.delete_subkey_all(&parent);
    result.unwrap();
}
