//! XDG autostart (`*.desktop` files). Disabling sets `Hidden=true`, the standard flag that
//! desktop environments' own startup settings use. Machine-wide entries are never edited:
//! disabling one writes an override with the same file name in the user's folder.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::{Scope, Source, StartupBackend, StartupEntry, StartupError};

const MAX_BYTES: u64 = 1 << 20;
const GROUP: &str = "[Desktop Entry]";

pub struct AutostartBackend {
    user_dir: PathBuf,
    system_dirs: Vec<PathBuf>,
}

impl AutostartBackend {
    pub fn new(user_dir: PathBuf, system_dirs: Vec<PathBuf>) -> Self {
        Self {
            user_dir,
            system_dirs,
        }
    }

    pub fn for_current_user() -> Option<Self> {
        let user = dirs::config_dir()?.join("autostart");
        let sys = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".into());
        let system = sys
            .split(':')
            .filter(|s| !s.is_empty())
            .map(|d| PathBuf::from(d).join("autostart"))
            .collect();
        Some(Self::new(user, system))
    }

    fn files_in(dir: &Path) -> Vec<(String, PathBuf)> {
        let Ok(rd) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut v: Vec<_> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let md = fs::symlink_metadata(e.path()).ok()?;
                (name.ends_with(".desktop") && md.is_file() && md.len() <= MAX_BYTES)
                    .then(|| (name, e.path()))
            })
            .collect();
        v.sort();
        v
    }

    fn find(&self, file: &str) -> Option<(PathBuf, Scope)> {
        let user = self.user_dir.join(file);
        if user.is_file() {
            return Some((user, Scope::User));
        }
        self.system_dirs
            .iter()
            .map(|d| d.join(file))
            .find(|p| p.is_file())
            .map(|p| (p, Scope::Machine))
    }
}

/// A file name that cannot point anywhere else.
fn valid_file_name(name: &str) -> bool {
    name.ends_with(".desktop")
        && name.len() > ".desktop".len()
        && !name.contains(['/', '\\', '\0'])
        && name != "."
        && name != ".."
}

fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut in_group = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_group = l == GROUP;
        } else if in_group {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}

fn is_enabled(text: &str) -> bool {
    value(text, "Hidden") != Some("true")
        && value(text, "X-GNOME-Autostart-enabled") != Some("false")
}

/// `text` with `Hidden` (and, if present, `X-GNOME-Autostart-enabled`) set for the state.
/// Everything else, including comments and other groups, is kept as it was.
pub(super) fn with_enabled(text: &str, enabled: bool) -> String {
    let hidden = if enabled { "false" } else { "true" };
    let gnome = if enabled { "true" } else { "false" };
    let mut out: Vec<String> = Vec::new();
    let (mut in_group, mut seen_group, mut set_hidden) = (false, false, false);
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            if in_group && !set_hidden {
                out.push(format!("Hidden={hidden}"));
                set_hidden = true;
            }
            in_group = l == GROUP;
            seen_group |= in_group;
            out.push(line.to_string());
            continue;
        }
        let key = if in_group {
            l.split_once('=').map(|(k, _)| k.trim())
        } else {
            None
        };
        match key {
            Some("Hidden") => {
                out.push(format!("Hidden={hidden}"));
                set_hidden = true;
            }
            Some("X-GNOME-Autostart-enabled") => {
                out.push(format!("X-GNOME-Autostart-enabled={gnome}"))
            }
            _ => out.push(line.to_string()),
        }
    }
    if !seen_group {
        out.insert(0, GROUP.to_string());
        out.insert(1, format!("Hidden={hidden}"));
    } else if !set_hidden {
        out.push(format!("Hidden={hidden}"));
    }
    out.join("\n") + "\n"
}

/// Writes `text` to `path` through a temporary file in the same folder, then renames it.
fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let mut tmp = tempfile_in(dir)?;
    tmp.1.write_all(text.as_bytes())?;
    tmp.1.sync_all()?;
    drop(tmp.1);
    fs::rename(&tmp.0, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp.0);
    })
}

fn tempfile_in(dir: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    for n in 0..100u32 {
        let p = dir.join(format!(".tidy-{}-{n}.tmp", std::process::id()));
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(f) => return Ok((p, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("could not create a temporary file"))
}

impl StartupBackend for AutostartBackend {
    fn list(&self) -> Result<Vec<StartupEntry>, StartupError> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        let dirs = std::iter::once((&self.user_dir, Scope::User))
            .chain(self.system_dirs.iter().map(|d| (d, Scope::Machine)));
        for (dir, scope) in dirs {
            for (file, path) in Self::files_in(dir) {
                // A user file with the same name overrides the machine-wide one.
                if !seen.insert(file.clone()) {
                    continue;
                }
                let Ok(text) = fs::read_to_string(&path) else {
                    continue;
                };
                let name = value(&text, "Name").unwrap_or(&file).to_string();
                out.push(StartupEntry {
                    id: format!("autostart:{file}"),
                    name,
                    command: value(&text, "Exec").unwrap_or("").to_string(),
                    source: Source::Autostart,
                    scope,
                    location: path.display().to_string(),
                    enabled: is_enabled(&text),
                    // A machine-wide entry is disabled through a user override, which
                    // never touches the system file.
                    can_toggle: true,
                });
            }
        }
        Ok(out)
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), StartupError> {
        let file = id
            .strip_prefix("autostart:")
            .filter(|f| valid_file_name(f))
            .ok_or_else(|| StartupError::InvalidId(id.into()))?;
        let (src, _) = self
            .find(file)
            .ok_or_else(|| StartupError::NotFound(id.into()))?;
        let text = fs::read_to_string(&src)?;
        let new = with_enabled(&text, enabled);
        fs::create_dir_all(&self.user_dir)?;
        write_atomic(&self.user_dir.join(file), &new)?;
        Ok(())
    }
}
