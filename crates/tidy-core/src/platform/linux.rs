use std::path::{Path, PathBuf};

pub(crate) use super::unix::{crosses_mount, is_link};

pub(crate) fn compare_key(p: &Path) -> PathBuf {
    p.to_path_buf()
}

pub(crate) fn system_protected_trees() -> Vec<PathBuf> {
    [
        "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/usr", "/etc", "/boot", "/dev", "/proc",
        "/sys", "/run", "/var", "/opt", "/srv", "/root", "/snap",
    ]
    .iter()
    .map(PathBuf::from)
    .collect()
}

pub(crate) fn system_protected_exact() -> Vec<PathBuf> {
    vec![PathBuf::from("/home")]
}

pub(crate) fn home_protected_subdirs() -> &'static [&'static str] {
    &[".ssh", ".gnupg", ".aws"]
}
