use std::path::{Path, PathBuf};

use crate::plan::{DeleteMode, Risk};
use crate::targets::{browser_cache_target, chromium_roots, firefox_roots, Locations, Target, DAY};

pub(crate) use super::unix::{crosses_mount, is_link, OwnerCheck};

pub(crate) fn normalize_separators(p: PathBuf) -> PathBuf {
    p
}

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

pub(crate) fn targets(loc: &Locations) -> Vec<Target> {
    let cache = &loc.cache;
    let chrome = cache.join("google-chrome");
    let chromium = cache.join("chromium");
    let brave = cache.join("BraveSoftware/Brave-Browser");
    let firefox = cache.join("mozilla/firefox");
    let chrome_dirs = ["Cache", "Code Cache", "GPUCache"];
    let trash = loc.home.join(".local/share/Trash");

    vec![
        Target::new(
            "linux.cache",
            "User cache",
            "Application caches in ~/.cache untouched for a week. Apps rebuild what they need.",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_roots([cache.clone()])
        .with_excludes([
            cache.join("google-chrome"),
            cache.join("chromium"),
            cache.join("BraveSoftware"),
            cache.join("mozilla"),
        ])
        .with_min_age(7 * DAY),
        browser_cache_target(
            "linux.browser.chrome",
            "Chrome",
            chromium_roots(&chrome, &chrome_dirs),
        ),
        browser_cache_target(
            "linux.browser.chromium",
            "Chromium",
            chromium_roots(&chromium, &chrome_dirs),
        ),
        browser_cache_target(
            "linux.browser.brave",
            "Brave",
            chromium_roots(&brave, &chrome_dirs),
        ),
        browser_cache_target(
            "linux.browser.firefox",
            "Firefox",
            firefox_roots(&firefox, "cache2"),
        ),
        Target::new(
            "linux.tmp",
            "Temporary files",
            "Files you own in the temp directory that have not been touched for a week.",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_roots([loc.temp.clone()])
        .with_min_age(7 * DAY)
        .owner_only(),
        Target::new(
            "linux.trash",
            "Trash",
            "Items you already deleted. Emptying the trash frees the space permanently.",
            Risk::Review,
            DeleteMode::PermanentCache,
        )
        .with_roots([trash.join("files"), trash.join("info")]),
    ]
}
