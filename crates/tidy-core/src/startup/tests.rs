use std::cell::RefCell;
use std::fs;
use std::path::Path;

use super::autostart::{with_enabled, AutostartBackend};
use super::launchd::LaunchAgentBackend;
use super::*;
use crate::audit::AuditLog;
use crate::journal::Journal;

const APP: &str = "[Desktop Entry]\nType=Application\nName=My App\nExec=/usr/bin/myapp --flag\n# keep me\n\n[Desktop Action x]\nName=Other\n";

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

struct Fx {
    _d: tempfile::TempDir,
    user: std::path::PathBuf,
    sys: std::path::PathBuf,
    audit: AuditLog,
    journal: Journal,
}

fn fx() -> Fx {
    let d = tempfile::tempdir().unwrap();
    let user = d.path().join("user/autostart");
    let sys = d.path().join("sys/autostart");
    fs::create_dir_all(&user).unwrap();
    fs::create_dir_all(&sys).unwrap();
    let audit = AuditLog::open(d.path().join("audit.jsonl")).unwrap();
    let journal = Journal::open(d.path().join("changes"));
    Fx {
        _d: d,
        user,
        sys,
        audit,
        journal,
    }
}

fn backend(f: &Fx) -> AutostartBackend {
    AutostartBackend::new(f.user.clone(), vec![f.sys.clone()])
}

#[test]
fn desktop_text_is_edited_surgically() {
    let off = with_enabled(APP, false);
    assert!(off.contains("Hidden=true"));
    assert!(off.contains("# keep me") && off.contains("[Desktop Action x]\nName=Other"));
    // Hidden went into the main group, before the next group.
    assert!(off.find("Hidden=true").unwrap() < off.find("[Desktop Action x]").unwrap());
    let on = with_enabled(&off, true);
    assert!(on.contains("Hidden=false") && !on.contains("Hidden=true"));
    assert_eq!(on.matches("Hidden=").count(), 1, "no duplicate keys");
    let g = with_enabled(
        "[Desktop Entry]\nX-GNOME-Autostart-enabled=true\nHidden=false\n",
        false,
    );
    assert!(g.contains("X-GNOME-Autostart-enabled=false") && g.contains("Hidden=true"));
    let bare = with_enabled("", false);
    assert!(bare.starts_with("[Desktop Entry]\nHidden=true"));
}

#[test]
fn autostart_lists_user_and_system_with_user_overriding() {
    let f = fx();
    write(&f.user.join("a.desktop"), APP);
    write(
        &f.sys.join("a.desktop"),
        "[Desktop Entry]\nName=System A\nExec=x\n",
    );
    write(
        &f.sys.join("b.desktop"),
        "[Desktop Entry]\nName=B\nExec=/bin/b\nHidden=true\n",
    );
    write(&f.user.join("notes.txt"), "ignored");
    let list = backend(&f).list().unwrap();
    assert_eq!(list.len(), 2);
    let a = list.iter().find(|e| e.id == "autostart:a.desktop").unwrap();
    assert_eq!(
        (a.name.as_str(), a.scope, a.enabled),
        ("My App", Scope::User, true)
    );
    assert_eq!(a.command, "/usr/bin/myapp --flag");
    let b = list.iter().find(|e| e.id == "autostart:b.desktop").unwrap();
    assert_eq!((b.scope, b.enabled), (Scope::Machine, false));
}

#[test]
fn disabling_a_user_entry_edits_only_that_file_and_is_reversible() {
    let f = fx();
    write(&f.user.join("a.desktop"), APP);
    let b = backend(&f);
    b.set_enabled("autostart:a.desktop", false).unwrap();
    assert!(!b.list().unwrap()[0].enabled);
    assert!(fs::read_to_string(f.user.join("a.desktop"))
        .unwrap()
        .contains("# keep me"));
    b.set_enabled("autostart:a.desktop", true).unwrap();
    assert!(b.list().unwrap()[0].enabled);
    // No temporary files left behind.
    assert_eq!(fs::read_dir(&f.user).unwrap().count(), 1);
}

#[test]
fn disabling_a_system_entry_writes_a_user_override_and_leaves_the_system_file_alone() {
    let f = fx();
    let sys_file = f.sys.join("s.desktop");
    write(&sys_file, "[Desktop Entry]\nName=S\nExec=/bin/s\n");
    let before = fs::read_to_string(&sys_file).unwrap();
    let b = backend(&f);
    b.set_enabled("autostart:s.desktop", false).unwrap();
    assert_eq!(fs::read_to_string(&sys_file).unwrap(), before);
    assert!(f.user.join("s.desktop").is_file());
    let e = &b.list().unwrap()[0];
    assert!(!e.enabled);
    assert_eq!(e.scope, Scope::User, "the override now wins");
    b.set_enabled("autostart:s.desktop", true).unwrap();
    assert!(b.list().unwrap()[0].enabled);
}

#[test]
fn bad_ids_cannot_escape_the_autostart_folder() {
    let f = fx();
    write(&f.user.join("a.desktop"), APP);
    let b = backend(&f);
    for id in [
        "autostart:../evil.desktop",
        "autostart:..\\evil.desktop",
        "autostart:/etc/passwd",
        "autostart:.desktop",
        "autostart:a.txt",
        "a.desktop",
        "",
    ] {
        assert!(
            matches!(b.set_enabled(id, false), Err(StartupError::InvalidId(_))),
            "{id}"
        );
    }
    assert!(matches!(
        b.set_enabled("autostart:missing.desktop", false),
        Err(StartupError::NotFound(_))
    ));
}

#[test]
fn launch_agents_rename_without_overwriting() {
    let d = tempfile::tempdir().unwrap();
    let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>Label</key><string>com.x.helper</string>
<key>ProgramArguments</key><array><string>/Applications/X.app/helper</string><string>-d</string></array></dict></plist>"#;
    write(&d.path().join("com.x.helper.plist"), plist);
    write(&d.path().join("bad.plist"), "not a plist");
    let b = LaunchAgentBackend::new(d.path().to_path_buf());
    let list = b.list().unwrap();
    let e = list
        .iter()
        .find(|e| e.id == "launchagent:com.x.helper.plist")
        .unwrap();
    assert_eq!((e.name.as_str(), e.enabled), ("com.x.helper", true));
    assert_eq!(e.command, "/Applications/X.app/helper -d");
    assert!(
        list.iter().any(|e| e.id == "launchagent:bad.plist"),
        "unreadable ones still listed"
    );

    b.set_enabled("launchagent:com.x.helper.plist", false)
        .unwrap();
    assert!(d.path().join("com.x.helper.plist.disabled").is_file());
    assert!(!d.path().join("com.x.helper.plist").exists());
    let list = b.list().unwrap();
    assert!(
        !list
            .iter()
            .find(|e| e.id.contains("helper"))
            .unwrap()
            .enabled
    );
    assert_eq!(
        fs::read_to_string(d.path().join("com.x.helper.plist.disabled")).unwrap(),
        plist
    );

    // Never clobber a file that is already there.
    write(&d.path().join("com.x.helper.plist"), "other");
    assert!(b
        .set_enabled("launchagent:com.x.helper.plist", true)
        .is_err());
    assert_eq!(
        fs::read_to_string(d.path().join("com.x.helper.plist")).unwrap(),
        "other"
    );
    fs::remove_file(d.path().join("com.x.helper.plist")).unwrap();
    b.set_enabled("launchagent:com.x.helper.plist", true)
        .unwrap();
    assert!(d.path().join("com.x.helper.plist").is_file());

    for id in [
        "launchagent:../x.plist",
        "launchagent:.hidden.plist",
        "launchagent:x.txt",
    ] {
        assert!(
            matches!(b.set_enabled(id, false), Err(StartupError::InvalidId(_))),
            "{id}"
        );
    }
}

/// A backend that remembers calls, to test `apply` independently of any OS.
struct Fake {
    entries: RefCell<Vec<StartupEntry>>,
    calls: RefCell<Vec<(String, bool)>>,
    fail: bool,
}

fn entry(id: &str, enabled: bool, can_toggle: bool) -> StartupEntry {
    StartupEntry {
        id: id.into(),
        name: id.into(),
        command: String::new(),
        source: Source::Autostart,
        scope: if can_toggle {
            Scope::User
        } else {
            Scope::Machine
        },
        location: String::new(),
        enabled,
        can_toggle,
    }
}

impl StartupBackend for Fake {
    fn list(&self) -> Result<Vec<StartupEntry>, StartupError> {
        Ok(self.entries.borrow().clone())
    }
    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), StartupError> {
        self.calls.borrow_mut().push((id.into(), enabled));
        if self.fail {
            return Err(StartupError::Io(std::io::Error::other("boom")));
        }
        Ok(())
    }
}

fn fake(fail: bool) -> Fake {
    Fake {
        entries: RefCell::new(vec![
            entry("u", true, true),
            entry("off", false, true),
            entry("m", true, false),
        ]),
        calls: RefCell::new(vec![]),
        fail,
    }
}

#[test]
fn apply_changes_and_audits() {
    let f = fx();
    let b = fake(false);
    apply(&b, &f.audit, &f.journal, "u", false).unwrap();
    assert_eq!(*b.calls.borrow(), [("u".to_string(), false)]);
    let log = f.audit.read_all().unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(
        (log[0].action, log[0].outcome),
        (AuditAction::Disable, AuditOutcome::Done)
    );
    assert_eq!(log[0].path, "u");
}

#[test]
fn apply_refuses_read_only_and_unknown_entries_and_records_it() {
    let f = fx();
    let b = fake(false);
    assert!(matches!(
        apply(&b, &f.audit, &f.journal, "m", false),
        Err(ApplyError::Startup(StartupError::ReadOnly(_)))
    ));
    assert!(matches!(
        apply(&b, &f.audit, &f.journal, "zzz", true),
        Err(ApplyError::Startup(StartupError::NotFound(_)))
    ));
    assert!(b.calls.borrow().is_empty());
    let log = f.audit.read_all().unwrap();
    assert!(log.iter().all(|r| r.outcome == AuditOutcome::Refused) && log.len() == 2);
}

#[test]
fn apply_is_a_no_op_when_already_in_the_requested_state() {
    let f = fx();
    let b = fake(false);
    apply(&b, &f.audit, &f.journal, "off", false).unwrap();
    assert!(b.calls.borrow().is_empty());
    assert!(!f.audit.path().exists());
}

#[test]
fn apply_records_backend_failures() {
    let f = fx();
    let b = fake(true);
    assert!(apply(&b, &f.audit, &f.journal, "u", false).is_err());
    let log = f.audit.read_all().unwrap();
    assert_eq!(log[0].outcome, AuditOutcome::Error);
    assert!(log[0].error.as_deref().unwrap().contains("boom"));
}

#[test]
fn an_unwritable_audit_log_is_an_error_and_a_refusal_changes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("blocker");
    fs::write(&blocker, b"x").unwrap();
    let bad = AuditLog::open(blocker.join("audit.jsonl")).unwrap();
    let b = fake(false);
    // A refusal never reaches the backend, and the audit failure is still surfaced.
    assert!(matches!(
        apply(&b, &bad, &Journal::open(d.path().join("j")), "m", false),
        Err(ApplyError::Audit(_))
    ));
    assert!(b.calls.borrow().is_empty());
}

#[test]
fn entries_serialize_to_json() {
    let e = entry("x", true, true);
    let back: StartupEntry = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
    assert_eq!(back, e);
}

/// Exercises the real registry, but only under a throwaway HKCU key that the test creates
/// and removes. Run explicitly: `cargo test -p tidy-core startup -- --ignored`.
#[cfg(windows)]
#[test]
#[ignore = "writes (and cleans up) a scratch key under HKCU"]
fn windows_registry_round_trip_under_a_scratch_key() {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};
    use winreg::RegKey;
    let base = format!(r"Software\TidyScratchTest{}", std::process::id());
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run, _) = hkcu.create_subkey(format!(r"{base}\Run")).unwrap();
    run.set_value("Demo", &r"C:\Gone\demo.exe --x").unwrap();
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("tool.cmd"), "echo").unwrap();

    let b = super::windows::WindowsBackend::scratch(&base, dir.path().to_path_buf());
    let result = std::panic::catch_unwind(|| {
        let l = b.list().unwrap();
        assert_eq!(l.len(), 2);
        assert!(l.iter().all(|e| e.enabled && e.can_toggle));
        b.set_enabled("run:hkcu:Demo", false).unwrap();
        b.set_enabled("startup:user:tool.cmd", false).unwrap();
        assert!(b.list().unwrap().iter().all(|e| !e.enabled));
        // The Run value itself is untouched.
        assert_eq!(
            run.get_value::<String, _>("Demo").unwrap(),
            r"C:\Gone\demo.exe --x"
        );
        b.set_enabled("run:hkcu:Demo", true).unwrap();
        assert!(
            b.list()
                .unwrap()
                .iter()
                .find(|e| e.name == "Demo")
                .unwrap()
                .enabled
        );
        assert!(matches!(
            b.set_enabled("run:hklm:Demo", false),
            Err(StartupError::ReadOnly(_))
        ));
        assert!(matches!(
            b.set_enabled("run:hkcu:Nope", false),
            Err(StartupError::NotFound(_))
        ));
        assert!(matches!(
            b.set_enabled("startup:user:..\\x", false),
            Err(StartupError::InvalidId(_))
        ));
    });
    let _ = hkcu
        .open_subkey_with_flags(&base, KEY_ALL_ACCESS)
        .map(|_| hkcu.delete_subkey_all(&base));
    result.unwrap();
}

#[test]
fn apply_saves_a_journal_entry_and_undo_reverses_it() {
    let f = fx();
    write(&f.user.join("a.desktop"), APP);
    let b = backend(&f);
    apply(&b, &f.audit, &f.journal, "autostart:a.desktop", false).unwrap();
    let changes = f.journal.list().unwrap();
    assert_eq!(changes.len(), 1);
    let c = &changes[0];
    assert!(c.description.contains("Disabled"));

    let (_, to) = undo(&b, &f.audit, &f.journal, c, true).unwrap();
    assert!(to);
    assert!(!b.list().unwrap()[0].enabled, "dry run changes nothing");
    undo(&b, &f.audit, &f.journal, c, false).unwrap();
    assert!(b.list().unwrap()[0].enabled);
    let c = f.journal.get(&c.id).unwrap();
    assert!(c.undone_at.is_some());
    assert!(matches!(
        undo(&b, &f.audit, &f.journal, &c, false),
        Err(UndoError::AlreadyUndone)
    ));
}

#[test]
fn undo_leaves_an_entry_alone_if_it_changed_in_the_meantime() {
    let f = fx();
    write(&f.user.join("a.desktop"), APP);
    let b = backend(&f);
    apply(&b, &f.audit, &f.journal, "autostart:a.desktop", false).unwrap();
    let c = f.journal.list().unwrap().remove(0);
    // Something else turns it back on.
    b.set_enabled("autostart:a.desktop", true).unwrap();
    assert!(matches!(
        undo(&b, &f.audit, &f.journal, &c, false),
        Err(UndoError::Conflict(_))
    ));
    // Or removes it altogether.
    fs::remove_file(f.user.join("a.desktop")).unwrap();
    assert!(matches!(
        undo(&b, &f.audit, &f.journal, &c, false),
        Err(UndoError::Conflict(_))
    ));
    assert!(f.journal.get(&c.id).unwrap().undone_at.is_none());
}

#[test]
fn undo_rejects_other_kinds_of_change() {
    let f = fx();
    let reg = Change {
        version: 1,
        id: "x".into(),
        ts: String::new(),
        description: String::new(),
        kind: ChangeKind::Registry {
            backup: std::path::PathBuf::from("b").into(),
            keys: vec![],
        },
        undone_at: None,
    };
    assert!(matches!(
        undo(&fake(false), &f.audit, &f.journal, &reg, false),
        Err(UndoError::WrongKind)
    ));
}
