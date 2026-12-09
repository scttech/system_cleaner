//! A read-only look at stale Windows registry references.
//!
//! Tidy never writes to the registry. This report exists so the claim "2,210 broken
//! registry entries" can be seen for what it is: a few stale pointers that Windows never
//! looks at, worth kilobytes, with no effect on speed or stability.
//!
//! Only unambiguous cases are counted: an install folder, App Paths target or startup
//! command that is an *absolute* path and does not exist. Bare command names (resolved
//! through `PATH`) and MSI uninstall commands are not judged.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    /// An installed-program entry whose install folder is gone.
    Uninstall,
    /// An "App Paths" shortcut whose program is gone.
    AppPath,
    /// A Run/RunOnce startup command whose program is gone.
    Startup,
}

/// One registry value as read, before judging it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRef {
    pub kind: RefKind,
    /// Key path, for display.
    pub location: String,
    /// Display name (program name or value name).
    pub name: String,
    /// The path or command line stored in the registry.
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DanglingRef {
    pub kind: RefKind,
    pub location: String,
    pub name: String,
    pub points_to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryReport {
    /// Entries examined.
    pub entries_checked: u64,
    pub dangling: Vec<DanglingRef>,
    /// Rough size of the dangling entries (names and data, as stored).
    pub approx_bytes: u64,
    /// What this does and does not mean.
    pub note: String,
}

/// Extracts the program path from a command line: `"C:\a b\x.exe" --flag` or
/// `C:\a\x.exe /s`. Unquoted paths with spaces are handled by looking for `.exe`.
pub fn command_executable(command: &str) -> Option<String> {
    let c = command.trim();
    if c.is_empty() {
        return None;
    }
    if let Some(rest) = c.strip_prefix('"') {
        let end = rest.find('"')?;
        let exe = &rest[..end];
        return (!exe.is_empty()).then(|| exe.to_string());
    }
    let lower = c.to_ascii_lowercase();
    if let Some(pos) = lower.find(".exe") {
        return Some(c[..pos + 4].to_string());
    }
    c.split_whitespace().next().map(str::to_string)
}

/// Expands `%VAR%` using `lookup`. Unknown variables are left as written.
pub fn expand_vars(text: &str, lookup: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => match lookup(&after[..end]) {
                Some(value) => {
                    out.push_str(&value);
                    rest = &after[end + 1..];
                }
                None => {
                    out.push('%');
                    rest = after;
                }
            },
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A path we can judge: absolute (drive-letter, UNC, or Unix-style absolute).
fn judge(path: &str) -> Option<PathBuf> {
    let p = path.trim().trim_matches('"');
    if p.is_empty() || p.contains('%') {
        return None; // unresolved variable: cannot tell
    }
    let pb = PathBuf::from(p);
    let windows_abs =
        p.len() >= 3 && p.as_bytes()[1] == b':' && matches!(p.as_bytes()[2], b'\\' | b'/');
    (pb.is_absolute() || windows_abs || p.starts_with(r"\\")).then_some(pb)
}

/// Decides which entries are dangling. `exists` and `lookup` are injected so this is pure.
pub fn assess(
    entries: &[RawRef],
    exists: impl Fn(&Path) -> bool,
    lookup: impl Fn(&str) -> Option<String>,
) -> RegistryReport {
    let mut dangling = Vec::new();
    let mut approx_bytes = 0u64;
    for e in entries {
        let target = match e.kind {
            // Uninstall: the value is already a folder. Others: a command or file.
            RefKind::Uninstall => Some(e.target.clone()),
            RefKind::AppPath | RefKind::Startup => command_executable(&e.target),
        };
        let Some(target) = target else { continue };
        let expanded = expand_vars(&target, &lookup);
        let Some(path) = judge(&expanded) else {
            continue;
        };
        if !exists(&path) {
            // UTF-16 storage: two bytes per character.
            approx_bytes += 2 * (e.location.len() + e.name.len() + e.target.len()) as u64;
            dangling.push(DanglingRef {
                kind: e.kind,
                location: e.location.clone(),
                name: e.name.clone(),
                points_to: path.display().to_string(),
            });
        }
    }
    let note = format!(
        "These {} entries total about {} KB. Windows looks registry entries up by name rather than scanning them, so stale ones do not slow it down or make it less stable. Tidy never modifies the registry; uninstall leftovers are best handled by reinstalling the program or using its own uninstaller.",
        dangling.len(),
        approx_bytes.div_ceil(1024)
    );
    RegistryReport {
        entries_checked: entries.len() as u64,
        dangling,
        approx_bytes,
        note,
    }
}

#[cfg(any(windows, test))]
use super::definitely_missing;

/// Reads the registry (read-only) and reports. `None` on platforms without a registry.
pub fn report() -> Option<RegistryReport> {
    #[cfg(windows)]
    {
        let entries = windows::read_entries();
        Some(assess(
            &entries,
            |p| !definitely_missing(p),
            |v| std::env::var(v).ok(),
        ))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
mod windows {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::{RegKey, HKEY};

    use super::{RawRef, RefKind};

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_32: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    const APP_PATHS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
    const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    const RUN_ONCE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";

    const HIVES: [(&str, HKEY); 2] = [("HKLM", HKEY_LOCAL_MACHINE), ("HKCU", HKEY_CURRENT_USER)];

    /// Every open uses `KEY_READ`; nothing here can modify the registry.
    pub(super) fn read_entries() -> Vec<RawRef> {
        let mut out = Vec::new();
        for (hive_name, hive) in HIVES {
            let root = RegKey::predef(hive);
            for path in [UNINSTALL, UNINSTALL_32] {
                subkey_values(
                    &root,
                    hive_name,
                    path,
                    "InstallLocation",
                    RefKind::Uninstall,
                    true,
                    &mut out,
                );
            }
            subkey_values(
                &root,
                hive_name,
                APP_PATHS,
                "",
                RefKind::AppPath,
                false,
                &mut out,
            );
            for path in [RUN, RUN_ONCE] {
                run_values(&root, hive_name, path, &mut out);
            }
        }
        out
    }

    /// For each subkey of `path`, reads `value` (the default value if empty).
    fn subkey_values(
        root: &RegKey,
        hive: &str,
        path: &str,
        value: &str,
        kind: RefKind,
        use_display_name: bool,
        out: &mut Vec<RawRef>,
    ) {
        let Ok(key) = root.open_subkey_with_flags(path, KEY_READ) else {
            return;
        };
        for sub_name in key.enum_keys().flatten() {
            let Ok(sub) = key.open_subkey_with_flags(&sub_name, KEY_READ) else {
                continue;
            };
            let Ok(target) = sub.get_value::<String, _>(value) else {
                continue;
            };
            if target.trim().is_empty() {
                continue;
            }
            let name = if use_display_name {
                sub.get_value::<String, _>("DisplayName")
                    .unwrap_or_else(|_| sub_name.clone())
            } else {
                sub_name.clone()
            };
            out.push(RawRef {
                kind,
                location: format!(r"{hive}\{path}\{sub_name}"),
                name,
                target,
            });
        }
    }

    fn run_values(root: &RegKey, hive: &str, path: &str, out: &mut Vec<RawRef>) {
        let Ok(key) = root.open_subkey_with_flags(path, KEY_READ) else {
            return;
        };
        for value_name in key.enum_values().flatten().map(|(n, _)| n) {
            if let Ok(target) = key.get_value::<String, _>(&value_name) {
                out.push(RawRef {
                    kind: RefKind::Startup,
                    location: format!(r"{hive}\{path}"),
                    name: value_name,
                    target,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: RefKind, name: &str, target: &str) -> RawRef {
        RawRef {
            kind,
            location: format!(r"HKCU\Test\{name}"),
            name: name.into(),
            target: target.into(),
        }
    }

    #[test]
    fn extracts_the_program_from_command_lines() {
        assert_eq!(
            command_executable(r#""C:\Program Files\A B\app.exe" --silent"#).as_deref(),
            Some(r"C:\Program Files\A B\app.exe")
        );
        assert_eq!(
            command_executable(r"C:\Tools\x.exe /s /q").as_deref(),
            Some(r"C:\Tools\x.exe")
        );
        assert_eq!(
            command_executable(r"C:\Program Files\Some App\run.EXE -a").as_deref(),
            Some(r"C:\Program Files\Some App\run.EXE")
        );
        assert_eq!(
            command_executable(r"C:\scripts\go.bat arg").as_deref(),
            Some(r"C:\scripts\go.bat")
        );
        assert_eq!(
            command_executable("rundll32.exe shell32.dll,Foo").as_deref(),
            Some("rundll32.exe")
        );
        assert_eq!(command_executable("   "), None);
        assert_eq!(command_executable(""), None);
        assert_eq!(command_executable(r#""unterminated"#), None);
        assert_eq!(command_executable(r#""" arg"#), None);
    }

    #[test]
    fn expands_variables_and_leaves_unknown_ones_alone() {
        let lookup = |v: &str| (v == "SystemRoot").then(|| r"C:\Windows".to_string());
        assert_eq!(
            expand_vars(r"%SystemRoot%\System32\a.exe", lookup),
            r"C:\Windows\System32\a.exe"
        );
        assert_eq!(expand_vars(r"%Nope%\a.exe", lookup), r"%Nope%\a.exe");
        assert_eq!(expand_vars("100% sure", lookup), "100% sure");
        assert_eq!(expand_vars("%%", lookup), "%%");
        assert_eq!(expand_vars("plain", lookup), "plain");
        assert_eq!(expand_vars("%", lookup), "%");
    }

    #[test]
    fn missing_absolute_paths_are_dangling_present_ones_are_not() {
        let entries = vec![
            raw(RefKind::Uninstall, "Gone App", r"C:\Program Files\GoneApp"),
            raw(
                RefKind::Uninstall,
                "Present App",
                r"C:\Program Files\PresentApp",
            ),
            raw(
                RefKind::Startup,
                "Updater",
                r#""C:\Old\updater.exe" /check"#,
            ),
            raw(RefKind::AppPath, "tool.exe", r"C:\Tools\tool.exe"),
        ];
        let exists = |p: &Path| {
            p.to_string_lossy().contains("PresentApp") || p.to_string_lossy().contains("tool.exe")
        };
        let r = assess(&entries, exists, |_| None);
        assert_eq!(r.entries_checked, 4);
        let names: Vec<_> = r.dangling.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Gone App", "Updater"]);
        assert_eq!(r.dangling[1].points_to, r"C:\Old\updater.exe");
        assert!(r.approx_bytes > 0);
    }

    #[test]
    fn ambiguous_entries_are_never_called_dangling() {
        let entries = vec![
            // Resolved through PATH: cannot judge.
            raw(RefKind::Startup, "a", "rundll32.exe shell32.dll,Foo"),
            raw(RefKind::Startup, "b", "cmd /c something"),
            // Unresolvable variable.
            raw(RefKind::Startup, "c", r"%UNKNOWN%\x.exe"),
            // Relative path.
            raw(RefKind::Uninstall, "d", r"relative\dir"),
            // Empty.
            raw(RefKind::Startup, "e", ""),
        ];
        let r = assess(&entries, |_| false, |_| None);
        assert!(r.dangling.is_empty(), "{:?}", r.dangling);
        assert_eq!(r.entries_checked, 5);
    }

    #[test]
    fn variables_are_expanded_before_judging() {
        let entries = vec![raw(RefKind::Startup, "x", r"%ProgramFiles%\Gone\g.exe")];
        let lookup = |v: &str| (v == "ProgramFiles").then(|| r"C:\Program Files".to_string());
        let r = assess(&entries, |_| false, lookup);
        assert_eq!(r.dangling.len(), 1);
        assert_eq!(r.dangling[0].points_to, r"C:\Program Files\Gone\g.exe");
    }

    #[test]
    fn only_not_found_counts_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let present = dir.path().join("here.txt");
        std::fs::write(&present, b"x").unwrap();
        assert!(!definitely_missing(&present));
        assert!(!definitely_missing(dir.path()));
        assert!(definitely_missing(&dir.path().join("nope.txt")));
    }

    #[test]
    fn the_note_says_it_is_harmless_and_that_tidy_does_not_edit_the_registry() {
        let r = assess(&[], |_| true, |_| None);
        assert!(r.note.contains("do not slow it down"));
        assert!(r.note.contains("never modifies the registry"));
    }

    #[test]
    fn the_size_estimate_is_tiny_even_for_thousands_of_entries() {
        let entries: Vec<_> = (0..2210)
            .map(|n| {
                raw(
                    RefKind::Uninstall,
                    &format!("App {n}"),
                    &format!(r"C:\Gone\App{n}"),
                )
            })
            .collect();
        let r = assess(&entries, |_| false, |_| None);
        assert_eq!(r.dangling.len(), 2210);
        // Norton's "2210 broken registries": about a megabyte at most.
        assert!(r.approx_bytes < 1024 * 1024, "{}", r.approx_bytes);
    }

    #[cfg(windows)]
    #[test]
    fn the_live_registry_read_works_and_changes_nothing() {
        let r = report().expect("windows has a registry");
        assert!(r.entries_checked > 0);
        // Reading twice gives the same answer: nothing was modified in between.
        let again = report().unwrap();
        assert_eq!(r.entries_checked, again.entries_checked);
        assert_eq!(r.dangling.len(), again.dangling.len());
    }

    #[cfg(not(windows))]
    #[test]
    fn other_platforms_have_no_registry_report() {
        assert!(report().is_none());
    }
}
