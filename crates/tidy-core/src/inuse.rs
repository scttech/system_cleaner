//! Best-effort detection of files that another process has open.
//!
//! Used by the scanner (so in-use files are not offered) and, later, re-checked by the
//! executor right before acting. It can only ever make Tidy *more* cautious: `Unknown`
//! is not treated as "safe", it just means this OS or this file gave no answer, and the
//! executor still skips whatever the OS refuses to delete.

use std::path::Path;

use crate::platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InUse {
    /// Another process has the file open.
    Yes,
    /// No process was found holding the file.
    No,
    /// Could not tell (unsupported OS, permissions, missing file).
    Unknown,
}

/// Checks files for use by other processes. Create one per scan: on Linux it snapshots
/// the open files of all processes you can inspect.
///
/// * **Windows:** tries an exclusive-share open; a sharing violation means in use. (This
///   briefly denies sharing, so another process opening the same file at that instant
///   could be refused. Rare and momentary.)
/// * **Linux:** looks through `/proc/*/fd`; only your own processes are visible.
/// * **macOS:** always `Unknown` for now.
pub struct InUseChecker(platform::InUseImpl);

impl InUseChecker {
    pub fn new() -> Self {
        Self(platform::InUseImpl::new())
    }

    pub fn check(&self, path: &Path) -> InUse {
        self.0.check(path)
    }
}

impl Default for InUseChecker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write_file;

    #[test]
    fn a_missing_file_is_unknown_not_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let c = InUseChecker::new();
        assert_eq!(c.check(&dir.path().join("nope")), InUse::Unknown);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn detects_a_file_held_open_and_clears_when_released() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("held.bin");
        write_file(&path, 10);

        let held = std::fs::File::open(&path).unwrap();
        // On Linux the checker snapshots /proc when created, so create it while open.
        let checker = InUseChecker::new();
        assert_eq!(checker.check(&path), InUse::Yes);

        drop(held);
        let checker = InUseChecker::new();
        assert_eq!(checker.check(&path), InUse::No);
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn an_idle_file_is_not_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("idle.bin");
        write_file(&path, 10);
        assert_eq!(InUseChecker::new().check(&path), InUse::No);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_reports_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.bin");
        write_file(&path, 1);
        assert_eq!(InUseChecker::new().check(&path), InUse::Unknown);
    }

    #[cfg(windows)]
    #[test]
    fn checking_does_not_disturb_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.bin");
        write_file(&path, 5);
        let c = InUseChecker::new();
        for _ in 0..3 {
            c.check(&path);
        }
        assert_eq!(std::fs::read(&path).unwrap().len(), 5);
    }
}
