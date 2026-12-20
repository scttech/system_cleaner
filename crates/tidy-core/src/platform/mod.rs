//! OS-specific behavior. Everything OS-dependent lives in the cfg-gated modules below;
//! shared logic elsewhere stays OS-agnostic.

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use self::windows as os;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use self::macos as os;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use self::linux as os;

#[cfg(unix)]
mod unix;

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
compile_error!("Tidy supports only Windows, macOS and Linux");

/// Normalizes a path for comparison: strips Windows verbatim prefixes and folds case
/// where the OS filesystem is typically case-insensitive. Folding can only make the
/// protected-path checks match more often, never less.
pub(crate) use os::compare_key;
/// True if `path` is on a different filesystem than its parent (a mount point).
/// Fails closed: returns true when it cannot tell.
pub(crate) use os::crosses_mount;
/// Total and free bytes of a drive. Only implemented on Windows; elsewhere it is `None`.
#[cfg(target_os = "windows")]
pub(crate) use os::drive_space;
/// Sensitive directories relative to the user's home, protected with everything beneath.
pub(crate) use os::home_protected_subdirs;
/// True if the metadata describes a symlink, junction or other reparse point.
pub(crate) use os::is_link;
/// True if the error means another process has the file open or locked.
pub(crate) use os::is_lock_error;
/// Roots of the fixed drives (`C:\`, `D:\`, ...). Only Windows has drive letters.
#[cfg(target_os = "windows")]
pub(crate) use os::local_drives;
#[cfg(not(target_os = "windows"))]
pub(crate) fn drive_space(_: &std::path::Path) -> Option<(u64, u64)> {
    None
}
/// Which processes own a visible window. Only Windows can say; elsewhere it is `None`.
#[cfg(target_os = "windows")]
pub(crate) use os::visible_window_pids;
#[cfg(not(target_os = "windows"))]
pub(crate) fn visible_window_pids() -> Option<std::collections::HashSet<u32>> {
    None
}
/// Makes separators uniform for paths assembled from "a/b" strings (a no-op off Windows).
pub(crate) use os::normalize_separators;
/// Lossless conversion of an OS string to code units (UTF-16 units on Windows, bytes on Unix).
pub(crate) use os::os_str_to_units;
/// Removes one file. On Windows a read-only file is made writable first (read-only is common
/// in package caches and does not mean "protected").
pub(crate) use os::remove_file;
/// Directories that are protected only as themselves (their contents are judged separately).
pub(crate) use os::system_protected_exact;
/// System directories that are never touched, including everything beneath them.
pub(crate) use os::system_protected_trees;
#[cfg(not(target_os = "windows"))]
pub(crate) fn local_drives() -> Vec<std::path::PathBuf> {
    Vec::new()
}
/// Registers (or replaces) the current user's scheduled scan with the OS scheduler.
pub(crate) use os::install_schedule;
/// Turns the scheduled scan off. Not an error if there is none.
pub(crate) use os::remove_schedule;
/// The built-in cleanup targets for this OS.
pub(crate) use os::targets as builtin_targets;
/// Inverse of [`os_str_to_units`]; `None` if a unit is out of range for this OS.
pub(crate) use os::units_to_os_string;
/// OS-specific in-use detection behind [`crate::inuse::InUseChecker`].
pub(crate) use os::InUseImpl;
/// Answers "is this entry owned by the current user?" (always true on Windows, where
/// per-user locations are already private to the user).
pub(crate) use os::OwnerCheck;
/// The system's own cleanup tools, and how to run one with administrator rights.
pub(crate) use os::{run_elevated, system_tasks};
