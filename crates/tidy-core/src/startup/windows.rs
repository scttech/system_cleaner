//! Windows startup entries: the `Run` keys and the Startup folders. Switching one writes
//! only its per-user `StartupApproved` value, the same flag Task Manager sets. The user's
//! `Run` key and Startup folder are changed only to remove an entry whose program is gone,
//! or to put it back (see `remove`). Machine-wide (HKLM, common Startup folder) entries are listed read-only.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use winreg::enums::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY, REG_EXPAND_SZ,
    REG_SZ,
};
use winreg::{RegKey, RegValue, HKEY};

use super::approved;
use super::{RemovableStartup, Saved, Scope, Source, StartupBackend, StartupEntry, StartupError};
use crate::clean::Disposer;
use crate::insights::shortcuts::{is_lnk, parse_lnk_target};
use crate::safety::{self, Action, Intent, Policy};

const CV: &str = r"Software\Microsoft\Windows\CurrentVersion";

pub struct WindowsBackend {
    run: String,
    approved_run: String,
    approved_folder: String,
    user_startup: Option<PathBuf>,
    /// Read the machine-wide locations too (always read-only).
    machine: bool,
}

impl WindowsBackend {
    pub fn new() -> Self {
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        Self {
            run: format!(r"{CV}\Run"),
            approved_run: format!(r"{CV}\Explorer\StartupApproved\Run"),
            approved_folder: format!(r"{CV}\Explorer\StartupApproved\StartupFolder"),
            user_startup: appdata.map(|a| a.join(r"Microsoft\Windows\Start Menu\Programs\Startup")),
            machine: true,
        }
    }

    /// A backend that lives entirely under `base` (an HKCU subkey) and `startup_dir`, with
    /// no machine-wide reads. For tests, so they never touch the real startup entries.
    #[cfg(test)]
    pub fn scratch(base: &str, startup_dir: PathBuf) -> Self {
        Self {
            run: format!(r"{base}\Run"),
            approved_run: format!(r"{base}\Approved\Run"),
            approved_folder: format!(r"{base}\Approved\Folder"),
            user_startup: Some(startup_dir),
            machine: false,
        }
    }

    fn approved_enabled(hive: HKEY, path: &str, name: &str) -> bool {
        RegKey::predef(hive)
            .open_subkey_with_flags(path, KEY_READ)
            .and_then(|k| k.get_raw_value(name))
            .map(|v| approved::decode(&v.bytes))
            .unwrap_or(true)
    }

    fn run_entries(&self, hive: HKEY, scope: Scope, out: &mut Vec<StartupEntry>) {
        let hive_name = if scope == Scope::User { "hkcu" } else { "hklm" };
        let Ok(key) = RegKey::predef(hive).open_subkey_with_flags(&self.run, KEY_READ) else {
            return;
        };
        for (name, _) in key.enum_values().flatten() {
            let command = key.get_value::<String, _>(&name).unwrap_or_default();
            out.push(StartupEntry {
                id: format!("run:{hive_name}:{name}"),
                name: name.clone(),
                command,
                source: Source::RegistryRun,
                scope,
                location: format!(r"{}\{}", hive_name.to_uppercase(), self.run),
                enabled: Self::approved_enabled(hive, &self.approved_run, &name),
                can_toggle: scope == Scope::User,
            });
        }
    }

    fn folder_entries(&self, dir: &Path, scope: Scope, out: &mut Vec<StartupEntry>) {
        let (kind, hive) = if scope == Scope::User {
            ("user", HKEY_CURRENT_USER)
        } else {
            ("common", HKEY_LOCAL_MACHINE)
        };
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(file) = e.file_name().into_string() else {
                continue;
            };
            if file.eq_ignore_ascii_case("desktop.ini")
                || !fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_file())
            {
                continue;
            }
            let command = fs::read(e.path())
                .ok()
                .filter(|_| file.to_lowercase().ends_with(".lnk"))
                .and_then(|b| parse_lnk_target(&b))
                .unwrap_or_else(|| file.clone());
            out.push(StartupEntry {
                id: format!("startup:{kind}:{file}"),
                name: file.clone(),
                command,
                source: Source::StartupFolder,
                scope,
                location: dir.display().to_string(),
                enabled: Self::approved_enabled(hive, &self.approved_folder, &file),
                can_toggle: scope == Scope::User,
            });
        }
    }

    fn write_approved(&self, path: &str, name: &str, enabled: bool) -> Result<(), StartupError> {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey_with_flags(path, KEY_SET_VALUE | KEY_READ)?;
        key.set_raw_value(
            name,
            &RegValue {
                bytes: approved::encode(enabled, secs).to_vec().into(),
                vtype: REG_BINARY,
            },
        )?;
        Ok(())
    }
}

fn plain_file_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\', '\0', ':']) && name != "." && name != ".."
}

impl WindowsBackend {
    fn run_key(&self, access: u32) -> std::io::Result<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(&self.run, access)
    }

    /// The path of a shortcut in the user's Startup folder. Refuses anything else.
    fn shortcut_path(&self, file: &str) -> Result<PathBuf, StartupError> {
        match &self.user_startup {
            Some(dir) if plain_file_name(file) && is_lnk(Path::new(file)) => Ok(dir.join(file)),
            _ => Err(StartupError::InvalidId(file.into())),
        }
    }
}

impl RemovableStartup for WindowsBackend {
    fn save(&self, id: &str) -> Result<Saved, StartupError> {
        let mut parts = id.splitn(3, ':');
        match (parts.next(), parts.next(), parts.next()) {
            (Some("run"), Some("hkcu"), Some(name)) => {
                let value = self.run_key(KEY_READ)?.get_raw_value(name)?;
                // Only text can start a program; anything else is not ours to guess at.
                if value.vtype != REG_SZ && value.vtype != REG_EXPAND_SZ {
                    return Err(StartupError::Changed(name.into()));
                }
                Ok(Saved::RegistryValue {
                    name: name.into(),
                    expandable: value.vtype == REG_EXPAND_SZ,
                    data: value.bytes.to_vec(),
                })
            }
            (Some("startup"), Some("user"), Some(file)) => Ok(Saved::Shortcut {
                file: file.into(),
                data: fs::read(self.shortcut_path(file)?)?,
            }),
            _ => Err(StartupError::InvalidId(id.into())),
        }
    }

    fn take_out(&self, saved: &Saved, disposer: &dyn Disposer) -> Result<(), StartupError> {
        match saved {
            Saved::RegistryValue { name, data, .. } => {
                let key = self.run_key(KEY_READ | KEY_SET_VALUE)?;
                if key.get_raw_value(name)?.bytes[..] != data[..] {
                    return Err(StartupError::Changed(name.clone()));
                }
                key.delete_value(name)?;
            }
            Saved::Shortcut { file, data } => {
                let path = self.shortcut_path(file)?;
                let roots: Vec<PathBuf> = self.user_startup.iter().cloned().collect();
                let intent = Intent {
                    action: Action::Trash,
                    roots: &roots,
                };
                let authorized = safety::authorize(&path, &intent, &Policy::for_selected_roots())
                    .map_err(|r| std::io::Error::other(r.to_string()))?;
                if fs::read(authorized.path())? != *data {
                    return Err(StartupError::Changed(file.clone()));
                }
                disposer.trash(&authorized)?;
            }
        }
        Ok(())
    }

    fn put_back(&self, saved: &Saved) -> Result<(), StartupError> {
        match saved {
            Saved::RegistryValue {
                name,
                expandable,
                data,
            } => {
                let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
                    .create_subkey_with_flags(&self.run, KEY_READ | KEY_SET_VALUE)?;
                if key.get_raw_value(name).is_ok() {
                    return Err(StartupError::Changed(name.clone()));
                }
                key.set_raw_value(
                    name,
                    &RegValue {
                        bytes: data.clone().into(),
                        vtype: if *expandable { REG_EXPAND_SZ } else { REG_SZ },
                    },
                )?;
            }
            Saved::Shortcut { file, data } => {
                // `create_new`: fails rather than overwrite.
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(self.shortcut_path(file)?)?;
                std::io::Write::write_all(&mut f, data)?;
            }
        }
        Ok(())
    }
}

impl StartupBackend for WindowsBackend {
    fn list(&self) -> Result<Vec<StartupEntry>, StartupError> {
        let mut out = Vec::new();
        self.run_entries(HKEY_CURRENT_USER, Scope::User, &mut out);
        if self.machine {
            self.run_entries(HKEY_LOCAL_MACHINE, Scope::Machine, &mut out);
        }
        if let Some(d) = &self.user_startup {
            self.folder_entries(d, Scope::User, &mut out);
        }
        if self.machine {
            if let Some(pd) = std::env::var_os("ProgramData") {
                let common =
                    PathBuf::from(pd).join(r"Microsoft\Windows\Start Menu\Programs\StartUp");
                self.folder_entries(&common, Scope::Machine, &mut out);
            }
        }
        Ok(out)
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), StartupError> {
        let mut parts = id.splitn(3, ':');
        match (parts.next(), parts.next(), parts.next()) {
            (Some("run"), Some("hkcu"), Some(name)) => {
                let exists = RegKey::predef(HKEY_CURRENT_USER)
                    .open_subkey_with_flags(&self.run, KEY_READ)
                    .and_then(|k| k.get_raw_value(name))
                    .is_ok();
                if !exists {
                    return Err(StartupError::NotFound(id.into()));
                }
                self.write_approved(&self.approved_run, name, enabled)
            }
            (Some("startup"), Some("user"), Some(file)) => {
                let dir = self
                    .user_startup
                    .as_ref()
                    .ok_or_else(|| StartupError::NotFound(id.into()))?;
                if !plain_file_name(file) {
                    return Err(StartupError::InvalidId(id.into()));
                }
                if !dir.join(file).is_file() {
                    return Err(StartupError::NotFound(id.into()));
                }
                self.write_approved(&self.approved_folder, file, enabled)
            }
            (Some("run"), Some("hklm"), _) | (Some("startup"), Some("common"), _) => {
                Err(StartupError::ReadOnly(id.into()))
            }
            _ => Err(StartupError::InvalidId(id.into())),
        }
    }
}
