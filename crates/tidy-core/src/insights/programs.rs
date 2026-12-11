//! Which installed program a startup entry belongs to, so a person can find it and
//! uninstall it with the system's own tools, which programs are installed in more than
//! one version, and what uninstalled ones left behind.
//!
//! Read-only. Tidy never uninstalls anything and never runs an uninstaller.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::insights::definitely_missing;
use crate::insights::leftovers::{self, Leftover};
use crate::insights::registry::expand_vars;
use crate::startup::StartupEntry;

/// A program the system lists as installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    /// The name shown in the system's list of installed programs.
    pub name: String,
    /// The folder it is installed in. Empty if the system does not say.
    pub folder: String,
    /// Empty if the system does not say.
    pub version: String,
}

/// One of several installed versions of the same program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Installed {
    /// The name shown in the system's list of installed programs.
    pub name: String,
    pub version: String,
    /// Listed as installed, but its folder is gone.
    pub files_missing: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProgramReport {
    /// Startup entry id to the name of the program it belongs to.
    pub by_entry: BTreeMap<String, String>,
    /// Programs installed in more than one version, newest first in each.
    pub several_versions: Vec<Vec<Installed>>,
    /// Ids of startup entries whose program is no longer there.
    pub missing: Vec<String>,
    /// Ids of the missing ones that Tidy can remove (see `startup::remove`).
    pub removable: Vec<String>,
    /// Folders that uninstalled programs did not remove.
    pub leftovers: Vec<Leftover>,
}

/// Folder names that hold many programs, so being inside one says nothing about which.
const SHARED_FOLDERS: &[&str] = &[
    "program files",
    "program files (x86)",
    "common files",
    "programdata",
    "appdata",
    "local",
    "roaming",
    "programs",
    "windows",
    "system32",
    "syswow64",
];

/// Lowercased, with `\` separators and no quotes or trailing separator.
fn tidy_path(p: &str) -> String {
    p.trim()
        .trim_matches('"')
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Whether a folder is specific enough to belong to one program.
fn is_own_folder(folder: &str) -> bool {
    let mut parts = folder.split('\\');
    // The drive, then at least one folder.
    let drive = parts.next().is_some_and(|d| d.ends_with(':'));
    let last = parts.rfind(|p| !p.is_empty());
    drive && last.is_some_and(|l| !SHARED_FOLDERS.contains(&l))
}

/// The program whose folder holds what `command` runs. The most specific folder wins.
pub fn owner<'a>(command: &str, programs: &'a [Program]) -> Option<&'a Program> {
    let command = expand_vars(command, |v| std::env::var(v).ok());
    let command = tidy_path(command.trim().trim_start_matches('"'));
    programs
        .iter()
        .map(|p| (tidy_path(&p.folder), p))
        .filter(|(folder, _)| {
            is_own_folder(folder)
                && command
                    .strip_prefix(folder.as_str())
                    .is_some_and(|rest| rest.starts_with('\\'))
        })
        .max_by_key(|(folder, _)| folder.len())
        .map(|(_, p)| p)
}

/// What is known about the installed programs behind `entries`.
pub fn report(entries: &[StartupEntry]) -> ProgramReport {
    let programs = installed();
    ProgramReport {
        by_entry: match_entries(entries, &programs),
        several_versions: several_versions(&programs),
        missing: entries
            .iter()
            .filter(|e| {
                crate::startup::starts_nothing(&e.command) || leftovers::runs_nothing(&e.command)
            })
            .map(|e| e.id.clone())
            .collect(),
        removable: entries
            .iter()
            .filter(|e| crate::startup::can_remove(e))
            .map(|e| e.id.clone())
            .collect(),
        leftovers: leftovers::on_this_computer(&programs),
    }
}

/// Things that are meant to be installed in several versions side by side.
const SIDE_BY_SIDE: &[&str] = &[
    "redistributable",
    "runtime",
    "sdk",
    ".net",
    "python",
    "java",
    "jdk",
    "driver",
    "update",
    "microsoft visual",
    "windows",
];

/// A program's name without its version, so that two versions compare equal. Whether it
/// is 32 or 64 bit is kept: having one of each is normal. `None` for things that are
/// expected to come in several versions.
fn product(p: &Program) -> Option<String> {
    let name = p.name.to_lowercase();
    if SIDE_BY_SIDE.iter().any(|s| name.contains(s)) {
        return None;
    }
    let mut words = Vec::new();
    let mut bits = "";
    for word in name.split([' ', '(', ')', ',']).filter(|w| !w.is_empty()) {
        match word {
            "x64" | "x86_64" | "amd64" | "64-bit" => bits = "64",
            "x86" | "32-bit" => bits = "32",
            "-" | "version" => {}
            w if w == p.version.to_lowercase() => {}
            w => {
                let number = w.strip_prefix('v').unwrap_or(w);
                let is_version = number.starts_with(|c: char| c.is_ascii_digit())
                    && number.contains('.')
                    && number.chars().all(|c| c.is_ascii_digit() || c == '.');
                if !is_version {
                    words.push(w);
                }
            }
        }
    }
    (!words.is_empty()).then(|| format!("{} {bits}", words.join(" ")))
}

/// The numbers in a version, for putting the newest first.
fn version_numbers(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect()
}

fn several_versions(programs: &[Program]) -> Vec<Vec<Installed>> {
    let mut groups: BTreeMap<String, Vec<&Program>> = BTreeMap::new();
    for p in programs.iter().filter(|p| !p.version.is_empty()) {
        if let Some(key) = product(p) {
            let group = groups.entry(key).or_default();
            // The same version listed twice is one installation seen twice.
            if !group.iter().any(|o| o.version == p.version) {
                group.push(p);
            }
        }
    }
    groups
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|mut g| {
            g.sort_by_key(|p| std::cmp::Reverse(version_numbers(&p.version)));
            g.into_iter()
                .map(|p| Installed {
                    name: p.name.clone(),
                    version: p.version.clone(),
                    files_missing: {
                        let folder = p.folder.trim().trim_matches('"');
                        !folder.is_empty() && definitely_missing(std::path::Path::new(folder))
                    },
                })
                .collect()
        })
        .collect()
}

fn match_entries(entries: &[StartupEntry], programs: &[Program]) -> BTreeMap<String, String> {
    entries
        .iter()
        .filter_map(|e| Some((e.id.clone(), owner(&e.command, programs)?.name.clone())))
        .collect()
}

/// Installed programs. Only Windows keeps a list that can be read this way.
#[cfg(not(windows))]
pub fn installed() -> Vec<Program> {
    Vec::new()
}

/// Installed programs, from the same registry keys Settings uses. Opened read-only.
#[cfg(windows)]
pub fn installed() -> Vec<Program> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;

    const KEYS: [&str; 2] = [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    let mut out = Vec::new();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for path in KEYS {
            let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(path, KEY_READ) else {
                continue;
            };
            for sub in key.enum_keys().flatten() {
                let Ok(sub) = key.open_subkey_with_flags(&sub, KEY_READ) else {
                    continue;
                };
                // Hidden entries do not appear in Settings, so there is nothing to find.
                if sub.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
                    continue;
                }
                let text = |name: &str| sub.get_value::<String, _>(name).unwrap_or_default();
                let name = text("DisplayName");
                if !name.trim().is_empty() {
                    out.push(Program {
                        name: name.trim().to_string(),
                        folder: text("InstallLocation"),
                        version: text("DisplayVersion").trim().to_string(),
                    });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, folder: &str) -> Program {
        Program {
            name: name.into(),
            folder: folder.into(),
            version: String::new(),
        }
    }

    fn versioned(name: &str, version: &str) -> Program {
        Program {
            name: name.into(),
            folder: String::new(),
            version: version.into(),
        }
    }

    fn flagged(programs: &[Program]) -> Vec<Vec<String>> {
        several_versions(programs)
            .into_iter()
            .map(|g| g.into_iter().map(|p| p.version).collect())
            .collect()
    }

    #[test]
    fn two_versions_of_a_program_are_reported_newest_first() {
        let programs = [
            versioned("Postman Agent x86_64 0.4.16", "0.4.16"),
            versioned("Postman x86_64 10.21.0", "10.21.0"),
            versioned("Postman Agent x64 0.6.0", "0.6.0"),
        ];
        assert_eq!(flagged(&programs), [["0.6.0", "0.4.16"]]);
    }

    #[test]
    fn newest_is_decided_by_number_not_by_spelling() {
        let programs = [versioned("Tool 9.0", "9.0"), versioned("Tool 10.0", "10.0")];
        assert_eq!(flagged(&programs), [["10.0", "9.0"]]);
    }

    #[test]
    fn things_meant_to_sit_side_by_side_are_not_reported() {
        let programs = [
            versioned("Python 3.11.4 (64-bit)", "3.11.4"),
            versioned("Python 3.12.1 (64-bit)", "3.12.1"),
            versioned("Microsoft Visual C++ 2013 Redistributable (x64)", "12.0"),
            versioned("Microsoft Visual C++ 2013 Redistributable (x64)", "12.1"),
            // One 32-bit and one 64-bit copy is normal.
            versioned("7-Zip 23.01 (x64)", "23.01"),
            versioned("7-Zip 22.00 (x86)", "22.00"),
            // The same version listed twice.
            versioned("Notes", "1.0"),
            versioned("Notes", "1.0"),
        ];
        assert!(flagged(&programs).is_empty(), "{:?}", flagged(&programs));
    }

    fn name_of<'a>(command: &str, programs: &'a [Program]) -> Option<&'a str> {
        owner(command, programs).map(|p| p.name.as_str())
    }

    #[test]
    fn matches_the_program_whose_folder_it_runs_from() {
        let programs = [
            program("Postman", r"C:\Users\me\AppData\Local\Postman"),
            program("Postman Agent", r"C:\Users\me\AppData\Local\PostmanAgent\"),
            program("Slack", r#""C:\Users\me\AppData\Local\slack""#),
        ];
        // Unquoted with spaces, quoted with arguments, and different letter case.
        assert_eq!(
            name_of(
                r"C:\Users\me\AppData\Local\PostmanAgent\Postman Agent.exe",
                &programs
            ),
            Some("Postman Agent")
        );
        assert_eq!(
            name_of(
                r#""C:\Users\me\AppData\Local\Slack\slack.exe" --startup"#,
                &programs
            ),
            Some("Slack")
        );
    }

    #[test]
    fn a_similar_folder_name_is_not_a_match() {
        let programs = [program("Postman", r"C:\Apps\Postman")];
        assert_eq!(name_of(r"C:\Apps\PostmanAgent\a.exe", &programs), None);
        assert_eq!(name_of(r"D:\Apps\Postman\a.exe", &programs), None);
        assert_eq!(name_of("", &programs), None);
    }

    #[test]
    fn the_most_specific_folder_wins() {
        let programs = [
            program("Suite", r"C:\Program Files\Vendor"),
            program("Tool", r"C:\Program Files\Vendor\Tool"),
        ];
        assert_eq!(
            name_of(r"C:\Program Files\Vendor\Tool\t.exe", &programs),
            Some("Tool")
        );
    }

    #[test]
    fn folders_shared_by_many_programs_match_nothing() {
        let programs = [
            program("a", r"C:\"),
            program("b", r"C:\Program Files"),
            program("c", r"C:\Windows\System32"),
            program("d", r"C:\Users\me\AppData\Local"),
            program("e", ""),
        ];
        for command in [
            r"C:\Program Files\x\x.exe",
            r"C:\Windows\System32\x.exe",
            r"C:\Users\me\AppData\Local\x.exe",
        ] {
            assert_eq!(name_of(command, &programs), None, "{command}");
        }
    }
}
