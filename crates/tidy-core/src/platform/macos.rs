use std::path::{Path, PathBuf};

use crate::inuse::InUse;

use crate::plan::{DeleteMode, Risk};
use crate::targets::{browser_cache_target, chromium_roots, firefox_roots, Locations, Target, DAY};

pub(crate) use super::unix::{
    crosses_mount, is_link, os_str_to_units, units_to_os_string, OwnerCheck,
};

/// macOS volumes are case-insensitive by default, so fold case when comparing.
pub(crate) fn normalize_separators(p: PathBuf) -> PathBuf {
    p
}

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

pub(crate) fn targets(loc: &Locations) -> Vec<Target> {
    let cache = &loc.cache;
    let chrome = cache.join("Google/Chrome");
    let brave = cache.join("BraveSoftware/Brave-Browser");
    let firefox = cache.join("Firefox/Profiles");
    let chrome_dirs = ["Cache", "Code Cache", "GPUCache"];

    vec![
        Target::new(
            "mac.caches",
            "User caches",
            "Application caches in ~/Library/Caches untouched for a week. Apps rebuild what they need.",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_roots([cache.clone()])
        .with_excludes([
            cache.join("Google"),
            cache.join("BraveSoftware"),
            cache.join("Firefox"),
        ])
        .with_min_age(7 * DAY),
        browser_cache_target(
            "mac.browser.chrome",
            "Chrome",
            chromium_roots(&chrome, &chrome_dirs),
        ),
        browser_cache_target(
            "mac.browser.brave",
            "Brave",
            chromium_roots(&brave, &chrome_dirs),
        ),
        browser_cache_target(
            "mac.browser.firefox",
            "Firefox",
            firefox_roots(&firefox, "cache2"),
        ),
        Target::new(
            "mac.logs",
            "User logs",
            "Log files in ~/Library/Logs older than a week.",
            Risk::Review,
            DeleteMode::Trash,
        )
        .with_roots([loc.home.join("Library/Logs")])
        .with_min_age(7 * DAY),
        Target::new(
            "mac.xcode-derived-data",
            "Xcode DerivedData",
            "Build products and indexes. Xcode regenerates them, but the next build is slower.",
            Risk::Review,
            DeleteMode::PermanentCache,
        )
        .with_roots([loc.home.join("Library/Developer/Xcode/DerivedData")]),
        Target::new(
            "mac.trash",
            "Trash",
            "Items you already deleted. Emptying the trash frees the space permanently.",
            Risk::Review,
            DeleteMode::PermanentCache,
        )
        .with_roots([loc.home.join(".Trash")]),
    ]
}

/// macOS has no cheap, dependency-free way to list open files, so this reports `Unknown`.
pub(crate) struct InUseImpl;

impl InUseImpl {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn check(&self, _path: &Path) -> InUse {
        InUse::Unknown
    }
}
