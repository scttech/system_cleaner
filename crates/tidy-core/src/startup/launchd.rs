//! macOS LaunchAgents in the user's `~/Library/LaunchAgents`. Disabling renames
//! `name.plist` to `name.plist.disabled` (launchd only loads `*.plist`); enabling renames
//! it back. The file is never edited or removed, and a rename never overwrites anything.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use super::{Scope, Source, StartupBackend, StartupEntry, StartupError};

const MAX_BYTES: u64 = 1 << 20;
const OFF: &str = ".disabled";

pub struct LaunchAgentBackend {
    dir: PathBuf,
}

impl LaunchAgentBackend {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn for_current_user() -> Option<Self> {
        Some(Self::new(dirs::home_dir()?.join("Library/LaunchAgents")))
    }
}

fn valid_base(name: &str) -> bool {
    name.ends_with(".plist")
        && name.len() > ".plist".len()
        && !name.contains(['/', '\\', '\0'])
        && !name.starts_with('.')
}

/// `(label, command)` from a plist, if it can be read (XML or binary).
fn describe(path: &Path) -> Option<(Option<String>, String)> {
    let md = fs::metadata(path).ok()?;
    if md.len() > MAX_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    let v = plist::Value::from_reader(Cursor::new(bytes)).ok()?;
    let d = v.as_dictionary()?;
    let label = d.get("Label").and_then(|l| l.as_string()).map(String::from);
    let command = if let Some(args) = d.get("ProgramArguments").and_then(|a| a.as_array()) {
        args.iter()
            .filter_map(|a| a.as_string())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        d.get("Program")
            .and_then(|p| p.as_string())
            .unwrap_or("")
            .to_string()
    };
    Some((label, command))
}

impl StartupBackend for LaunchAgentBackend {
    fn list(&self) -> Result<Vec<StartupEntry>, StartupError> {
        let Ok(rd) = fs::read_dir(&self.dir) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let Ok(file) = e.file_name().into_string() else {
                continue;
            };
            let (base, enabled) = match file.strip_suffix(OFF) {
                Some(b) => (b.to_string(), false),
                None => (file.clone(), true),
            };
            if !valid_base(&base) || !fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file()) {
                continue;
            }
            let (label, command) = describe(&e.path()).unwrap_or((None, String::new()));
            out.push(StartupEntry {
                id: format!("launchagent:{base}"),
                name: label.unwrap_or_else(|| base.trim_end_matches(".plist").to_string()),
                command,
                source: Source::LaunchAgent,
                scope: Scope::User,
                location: e.path().display().to_string(),
                enabled,
                can_toggle: true,
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(out)
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), StartupError> {
        let base = id
            .strip_prefix("launchagent:")
            .filter(|b| valid_base(b))
            .ok_or_else(|| StartupError::InvalidId(id.into()))?;
        let on = self.dir.join(base);
        let off = self.dir.join(format!("{base}{OFF}"));
        let (from, to) = if enabled { (off, on) } else { (on, off) };
        if !from.is_file() {
            // Already in the requested state counts as success; missing entirely does not.
            return if to.is_file() {
                Ok(())
            } else {
                Err(StartupError::NotFound(id.into()))
            };
        }
        if to.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{} already exists; not overwriting it", to.display()),
            )
            .into());
        }
        fs::rename(from, to)?;
        Ok(())
    }
}
