//! Helpers for locating browser cache directories. OS-agnostic: each OS module passes in
//! the base directory where that browser keeps its profiles.

use std::fs;
use std::path::{Path, PathBuf};

use super::Target;
use crate::plan::{DeleteMode, Risk};

/// Cache directories of every Chromium profile ("Default", "Profile 1", ...) under
/// `user_data`. Only directories that exist are returned, in a stable order.
pub(crate) fn chromium_roots(user_data: &Path, cache_dirs: &[&str]) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(user_data) else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name == "Default" || name.starts_with("Profile ")
        })
        .flat_map(|e| cache_dirs.iter().map(move |c| e.path().join(c)))
        .filter(|p| p.is_dir())
        .collect();
    roots.sort();
    roots
}

/// `<profile>/<cache_dir>` for each Firefox profile directory under `profiles`.
pub(crate) fn firefox_roots(profiles: &Path, cache_dir: &str) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(profiles) else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path().join(cache_dir))
        .filter(|p| p.is_dir())
        .collect();
    roots.sort();
    roots
}

/// A pure-cache target for one browser.
pub(crate) fn browser_cache_target(id: &str, name: &str, roots: Vec<PathBuf>) -> Target {
    Target::new(
        id,
        format!("{name} cache"),
        format!("Cached web content for {name}. It is rebuilt as you browse; close the browser first for best results."),
        Risk::Safe,
        DeleteMode::PermanentCache,
    )
    .with_roots(roots)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::write_file;

    #[test]
    fn chromium_finds_default_and_numbered_profiles_only() {
        let t = tempfile::tempdir().unwrap();
        let ud = t.path();
        for p in [
            "Default",
            "Profile 1",
            "Profile 2",
            "System Profile",
            "Crashpad",
        ] {
            write_file(&ud.join(p).join("Cache/data"), 1);
            write_file(&ud.join(p).join("GPUCache/data"), 1);
        }
        write_file(&ud.join("Local State"), 1);
        let roots = chromium_roots(ud, &["Cache", "GPUCache", "Code Cache"]);
        let names: Vec<String> = roots
            .iter()
            .map(|r| {
                format!(
                    "{}/{}",
                    r.parent().unwrap().file_name().unwrap().to_string_lossy(),
                    r.file_name().unwrap().to_string_lossy()
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                "Default/Cache",
                "Default/GPUCache",
                "Profile 1/Cache",
                "Profile 1/GPUCache",
                "Profile 2/Cache",
                "Profile 2/GPUCache"
            ]
        );
    }

    #[test]
    fn chromium_missing_base_yields_nothing() {
        let t = tempfile::tempdir().unwrap();
        assert!(chromium_roots(&t.path().join("nope"), &["Cache"]).is_empty());
    }

    #[test]
    fn firefox_finds_each_profile_with_a_cache() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("abc.default/cache2/entries/x"), 1);
        write_file(&t.path().join("def.dev-edition/cache2/y"), 1);
        write_file(&t.path().join("ghi.nocache/other/z"), 1);
        write_file(&t.path().join("profiles.ini"), 1);
        let roots = firefox_roots(t.path(), "cache2");
        assert_eq!(roots.len(), 2);
        assert!(roots.iter().all(|r| r.ends_with("cache2")));
    }

    #[test]
    fn browser_target_is_safe_pure_cache() {
        let t = browser_cache_target("x.chrome", "Chrome", vec![PathBuf::from("/a")]);
        assert_eq!(t.risk, Risk::Safe);
        assert_eq!(t.mode, DeleteMode::PermanentCache);
        assert_eq!(t.label, "Chrome cache");
        assert!(!t.needs_elevation);
    }
}
