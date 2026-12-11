//! Folders left behind by programs that have been uninstalled, and startup entries that
//! point at a program which is no longer there.
//!
//! Only what can be known for certain is reported. Guessing from a folder's name whether
//! its program is still installed would sooner or later point at somebody's data. Squirrel,
//! the installer behind many desktop apps, writes a `.dead` file into a program's folder
//! when it uninstalls it, so those can be reported without guessing.
//!
//! Read-only. Removing one, when the person asks, is [`crate::leftover_clean`].

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::insights::definitely_missing;
use crate::insights::programs::Program;
use crate::insights::registry::{command_executable, expand_vars};

/// A folder an uninstaller did not remove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Leftover {
    /// The folder's name, which is normally the program's.
    pub name: String,
    pub folder: String,
    pub bytes: u64,
    /// A folder of the same name holding settings and data, if there is one. It may
    /// contain work the person wants to keep.
    pub data_folder: Option<String>,
}

/// Whether `name` is a program other than the installer's own updater.
fn is_program(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".exe") && name != "update.exe" && name != "squirrel.exe"
}

fn is_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

/// Names and kinds of what is directly in `dir`. Links are neither files nor folders here,
/// so they are never followed.
fn list(dir: &Path) -> std::io::Result<Vec<(String, PathBuf, std::fs::FileType)>> {
    std::fs::read_dir(dir)?
        .map(|e| {
            let e = e?;
            let name = e.file_name().to_string_lossy().into_owned();
            Ok((name, e.path(), e.file_type()?))
        })
        .collect()
}

/// No program anywhere inside. Anything that cannot be read counts as holding one.
fn holds_no_program(dir: &Path) -> bool {
    list(dir).is_ok_and(|items| {
        items.iter().all(|(name, path, kind)| {
            if kind.is_dir() {
                holds_no_program(path)
            } else {
                !is_program(name)
            }
        })
    })
}

/// Marked as uninstalled, with no program left in it. A reinstall puts the program back, so
/// an old marker alone is not enough.
fn is_uninstalled(folder: &Path) -> bool {
    is_file(&folder.join(".dead"))
        && is_file(&folder.join("Update.exe"))
        && holds_no_program(folder)
}

/// Whether `folder` is something an uninstaller left behind: marked as removed, empty of
/// programs, and not claimed by anything installed.
pub fn is_leftover(folder: &Path, installed: &[Program]) -> bool {
    let this = comparable(&folder.to_string_lossy());
    let inside = format!("{this}/");
    let claimed = installed.iter().any(|p| {
        let c = comparable(&p.folder);
        c == this || c.starts_with(&inside)
    });
    !claimed && is_uninstalled(folder)
}

pub(crate) fn size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for (_, path, kind) in list(&dir).unwrap_or_default() {
            if kind.is_dir() {
                todo.push(path);
            } else if kind.is_file() {
                total += std::fs::symlink_metadata(&path).map_or(0, |m| m.len());
            }
        }
    }
    total
}

/// Leftovers directly inside `programs_dir`. `data_dir` is where the same programs keep
/// settings. A folder that an installed program claims is never reported.
pub fn find(programs_dir: &Path, data_dir: Option<&Path>, installed: &[Program]) -> Vec<Leftover> {
    let mut out: Vec<Leftover> = list(programs_dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, path, kind)| kind.is_dir() && is_leftover(path, installed))
        .map(|(name, path, _)| Leftover {
            data_folder: data_dir
                .map(|d| d.join(&name))
                .filter(|d| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir()))
                .map(|d| d.to_string_lossy().into_owned()),
            bytes: size(&path),
            folder: path.to_string_lossy().into_owned(),
            name,
        })
        .collect();
    out.sort_by_key(|l| l.name.to_lowercase());
    out
}

/// Lowercased, with `/` separators and no quotes or trailing separator.
fn comparable(path: &str) -> String {
    path.trim()
        .trim_matches('"')
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

/// The program `command` runs, if it is a full path to an `.exe`. Anything less certain
/// gives `None`, so it is never called missing.
fn target(command: &str) -> Option<PathBuf> {
    let exe = command_executable(command)?;
    let exe = expand_vars(&exe, |v| std::env::var(v).ok());
    let full = exe.as_bytes().get(1..3) == Some(br":\");
    (full && !exe.contains('%') && exe.to_ascii_lowercase().ends_with(".exe"))
        .then(|| PathBuf::from(exe))
}

/// Whether what `command` runs is gone. A drive that is not plugged in does not count.
pub fn runs_nothing(command: &str) -> bool {
    cfg!(windows)
        && target(command).is_some_and(|t| {
            t.ancestors().last().is_some_and(Path::exists) && definitely_missing(&t)
        })
}

/// Where this kind of program is installed. Only Windows programs use the installer this
/// recognizes.
pub fn programs_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

/// Leftovers on this computer.
pub fn on_this_computer(installed: &[Program]) -> Vec<Leftover> {
    let Some(local) = programs_dir() else {
        return Vec::new();
    };
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    find(&local, roaming.as_deref(), installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// What Squirrel leaves after uninstalling.
    fn uninstalled(root: &Path, name: &str) {
        write(&root.join(name).join(".dead"), b" ");
        write(&root.join(name).join("Update.exe"), b"123456789");
        write(&root.join(name).join("app-1.0.0/squirrel.exe"), b"12345");
    }

    fn names(found: &[Leftover]) -> Vec<&str> {
        found.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn reports_an_uninstalled_program_with_its_size_and_data() {
        let local = tempfile::tempdir().unwrap();
        let roaming = tempfile::tempdir().unwrap();
        uninstalled(local.path(), "Agent");
        uninstalled(local.path(), "NoData");
        write(&roaming.path().join("Agent/settings.json"), b"{}");

        let found = find(local.path(), Some(roaming.path()), &[]);
        assert_eq!(names(&found), ["Agent", "NoData"]);
        assert_eq!(found[0].bytes, 15);
        assert!(found[0].data_folder.as_deref().unwrap().ends_with("Agent"));
        assert_eq!(found[1].data_folder, None);
        // Looking changes nothing.
        assert!(local.path().join("Agent/Update.exe").exists());
    }

    #[test]
    fn anything_that_may_still_be_in_use_is_not_reported() {
        let local = tempfile::tempdir().unwrap();
        let root = local.path();
        // No marker: installed, or removed by something we cannot read.
        write(&root.join("Unmarked/Update.exe"), b"x");
        // A marker without Squirrel's updater is somebody else's file.
        write(&root.join("Other/.dead"), b"x");
        // Reinstalled over an old marker.
        uninstalled(root, "Back");
        write(&root.join("Back/app-2.0.0/Back.exe"), b"x");
        uninstalled(root, "Stub");
        write(&root.join("Stub/Stub.exe"), b"x");
        uninstalled(root, "Deep");
        write(&root.join("Deep/current/bin/Deep.exe"), b"x");
        // Listed as installed.
        uninstalled(root, "Listed");
        let listed = Program {
            name: "Listed".into(),
            folder: root.join("Listed").to_string_lossy().into_owned(),
            version: String::new(),
        };

        assert_eq!(names(&find(root, None, &[listed])), Vec::<&str>::new());
    }

    #[test]
    fn only_a_full_path_to_a_program_can_be_called_missing() {
        let full = |c| target(c).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(
            full(r"C:\Apps\Postman Agent\Postman Agent.exe").as_deref(),
            Some(r"C:\Apps\Postman Agent\Postman Agent.exe")
        );
        assert_eq!(
            full(r#""C:\Apps\a.exe" --startup"#).as_deref(),
            Some(r"C:\Apps\a.exe")
        );
        for unsure in [
            "",
            r#""""#,
            "a.exe",
            r"C:\Program Files\x\run.cmd",
            "%NOPE_NOT_SET%\\a.exe",
        ] {
            assert_eq!(full(unsure), None, "{unsure}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_startup_command_whose_program_is_gone_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("here.exe");
        write(&here, b"x");
        assert!(!runs_nothing(&format!("\"{}\"", here.display())));
        assert!(runs_nothing(&format!(
            "\"{}\"",
            dir.path().join("gone.exe").display()
        )));
    }
}
