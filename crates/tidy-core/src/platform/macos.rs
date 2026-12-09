use std::path::{Path, PathBuf};

pub(crate) use super::unix::{crosses_mount, is_link};

/// macOS volumes are case-insensitive by default, so fold case when comparing.
pub(crate) fn compare_key(p: &Path) -> PathBuf {
    PathBuf::from(p.to_string_lossy().to_lowercase())
}

pub(crate) fn system_protected_trees() -> Vec<PathBuf> {
    [
        "/System",
        "/Library",
        "/Applications",
        "/usr",
        "/bin",
        "/sbin",
        "/etc",
        "/opt",
        "/cores",
        "/private/etc",
    ]
    .iter()
    .map(PathBuf::from)
    .collect()
}

pub(crate) fn system_protected_exact() -> Vec<PathBuf> {
    ["/Users", "/Volumes", "/private", "/private/var"]
        .iter()
        .map(PathBuf::from)
        .collect()
}

pub(crate) fn home_protected_subdirs() -> &'static [&'static str] {
    &[
        ".ssh",
        ".gnupg",
        ".aws",
        "Library/Keychains",
        "Library/Mobile Documents",
    ]
}
