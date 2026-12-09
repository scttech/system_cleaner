use std::ffi::OsString;
use std::fs::Metadata;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Strips `\\?\` / `\\?\UNC\` prefixes (added by `canonicalize`) and lowercases.
pub(crate) fn compare_key(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let s = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    };
    PathBuf::from(s.to_lowercase())
}

/// Symlinks, junctions, and other reparse points (this also covers cloud-file
/// placeholders such as OneDrive, which are deliberately left alone).
pub(crate) fn is_link(md: &Metadata) -> bool {
    md.file_type().is_symlink() || md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Volume mount points are reparse points, so `is_link` already refuses them.
pub(crate) fn crosses_mount(_path: &Path) -> bool {
    false
}

fn env_or(name: &str, default: &str) -> PathBuf {
    let v: OsString = std::env::var_os(name).unwrap_or_else(|| default.into());
    PathBuf::from(v)
}

pub(crate) fn system_protected_trees() -> Vec<PathBuf> {
    let drive = env_or("SystemDrive", "C:");
    let mut v = vec![
        env_or("SystemRoot", r"C:\Windows"),
        env_or("ProgramFiles", r"C:\Program Files"),
        env_or("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        env_or("ProgramW6432", r"C:\Program Files"),
        env_or("ProgramData", r"C:\ProgramData"),
    ];
    for name in ["Recovery", "System Volume Information"] {
        let mut p = drive.clone().into_os_string();
        p.push("\\");
        v.push(PathBuf::from(p).join(name));
    }
    v
}

pub(crate) fn system_protected_exact() -> Vec<PathBuf> {
    Vec::new()
}

pub(crate) fn home_protected_subdirs() -> &'static [&'static str] {
    &[".ssh", ".gnupg", ".aws"]
}
