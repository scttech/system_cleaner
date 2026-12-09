//! Helpers shared by unit tests. Tests only ever touch `tempfile` fixtures.

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Creates a directory link (symlink on Unix, junction on Windows). Returns false if the
/// environment does not permit it, in which case the calling test should skip itself.
pub(crate) fn dir_link(link: &Path, target: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

/// Writes a file of `len` bytes, creating parent directories.
pub(crate) fn write_file(path: &Path, len: usize) {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(path, vec![b'x'; len]).unwrap();
}

/// Backdates a file's modification time by `age`.
pub(crate) fn age_file(path: &Path, age: Duration) {
    let f = File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - age).unwrap();
}

/// Backdates a directory's own modification time by `age`. Do this *after* creating
/// its contents, since adding or removing entries updates it.
pub(crate) fn age_dir(path: &Path, age: Duration) {
    #[cfg(windows)]
    let f = {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        File::options()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .unwrap()
    };
    #[cfg(unix)]
    let f = File::open(path).unwrap();
    f.set_modified(SystemTime::now() - age).unwrap();
}

/// A file name that is not valid Unicode (lone surrogate on Windows, bad UTF-8 on Unix).
pub(crate) fn non_unicode_name() -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(vec![b'b', b'a', b'd', 0xFF, 0xFE])
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        OsString::from_wide(&[0x62, 0x61, 0x64, 0xD800])
    }
}
