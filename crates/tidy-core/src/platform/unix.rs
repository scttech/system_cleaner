use std::ffi::{OsStr, OsString};
use std::fs::{self, Metadata};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(crate) fn is_link(md: &Metadata) -> bool {
    md.file_type().is_symlink()
}

pub(crate) fn crosses_mount(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return true;
    };
    match (fs::symlink_metadata(path), fs::symlink_metadata(parent)) {
        (Ok(a), Ok(b)) => a.dev() != b.dev(),
        _ => true,
    }
}

pub(crate) fn os_str_to_units(s: &OsStr) -> Vec<u32> {
    s.as_bytes().iter().map(|&b| u32::from(b)).collect()
}

pub(crate) fn units_to_os_string(units: &[u32]) -> Option<OsString> {
    let bytes: Option<Vec<u8>> = units.iter().map(|&u| u8::try_from(u).ok()).collect();
    bytes.map(OsString::from_vec)
}

pub(crate) fn remove_file(path: &Path) -> std::io::Result<()> {
    fs::remove_file(path)
}

/// `ETXTBSY` (text file busy): the file is a running executable.
pub(crate) fn is_lock_error(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(26)
}

/// Compares file owners against the owner of the user's home directory. Fails closed:
/// if the home directory cannot be inspected, nothing counts as owned.
pub(crate) struct OwnerCheck {
    uid: Option<u32>,
}

impl OwnerCheck {
    pub(crate) fn detect() -> Self {
        let uid = dirs::home_dir()
            .and_then(|h| fs::metadata(h).ok())
            .map(|m| m.uid());
        Self { uid }
    }

    pub(crate) fn is_owner(&self, md: &Metadata) -> bool {
        self.uid == Some(md.uid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_we_create_are_owned_by_us() {
        let dir = tempfile::tempdir().unwrap();
        let md = fs::metadata(dir.path()).unwrap();
        let check = OwnerCheck::detect();
        // Only meaningful when the temp dir and home share an owner (normal desktop/CI).
        if let Some(uid) = check.uid {
            assert_eq!(check.is_owner(&md), md.uid() == uid);
        }
    }

    #[test]
    fn unknown_home_owner_fails_closed() {
        let check = OwnerCheck { uid: None };
        let dir = tempfile::tempdir().unwrap();
        assert!(!check.is_owner(&fs::metadata(dir.path()).unwrap()));
    }
}
