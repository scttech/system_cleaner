//! Where browsers keep their profiles, and which of them are open.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;
use sysinfo::{ProcessesToUpdate, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Browser {
    Chrome,
    Edge,
    Brave,
    Chromium,
    Firefox,
}

impl Browser {
    pub(super) const ALL: [Browser; 5] = [
        Browser::Chrome,
        Browser::Edge,
        Browser::Brave,
        Browser::Chromium,
        Browser::Firefox,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Browser::Chrome => "chrome",
            Browser::Edge => "edge",
            Browser::Brave => "brave",
            Browser::Chromium => "chromium",
            Browser::Firefox => "firefox",
        }
    }

    /// The browser with this [`id`](Self::id).
    pub fn from_id(id: &str) -> Option<Browser> {
        Browser::ALL.into_iter().find(|b| b.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Browser::Chrome => "Google Chrome",
            Browser::Edge => "Microsoft Edge",
            Browser::Brave => "Brave",
            Browser::Chromium => "Chromium",
            Browser::Firefox => "Firefox",
        }
    }

    /// What its processes are called, lowercased and without `.exe`. Some Linux builds of
    /// Chromium call themselves `chrome`, so that counts for both.
    pub(super) fn process_names(self) -> &'static [&'static str] {
        match self {
            Browser::Chrome => &["chrome", "google chrome", "google-chrome"],
            Browser::Edge => &["msedge", "microsoft edge"],
            Browser::Brave => &["brave", "brave browser", "brave-browser"],
            // Linux cuts process names off at 15 characters.
            Browser::Chromium => &["chromium", "chromium-browse", "chrome"],
            Browser::Firefox => &["firefox", "firefox-bin", "firefox-esr"],
        }
    }
}

/// A folder holding one browser's profiles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserDir {
    pub browser: Browser,
    pub root: PathBuf,
}

/// The browser folders that exist for the current user.
pub fn installed() -> Vec<BrowserDir> {
    let mut all: Vec<(Browser, Option<PathBuf>, &str)> = Vec::new();
    if cfg!(windows) {
        let local = dirs::data_local_dir();
        all.extend([
            (Browser::Chrome, local.clone(), "Google/Chrome/User Data"),
            (Browser::Edge, local.clone(), "Microsoft/Edge/User Data"),
            (
                Browser::Brave,
                local.clone(),
                "BraveSoftware/Brave-Browser/User Data",
            ),
            (Browser::Chromium, local, "Chromium/User Data"),
            (
                Browser::Firefox,
                dirs::config_dir(),
                "Mozilla/Firefox/Profiles",
            ),
        ]);
    } else if cfg!(target_os = "macos") {
        let support = dirs::config_dir();
        all.extend([
            (Browser::Chrome, support.clone(), "Google/Chrome"),
            (Browser::Edge, support.clone(), "Microsoft Edge"),
            (
                Browser::Brave,
                support.clone(),
                "BraveSoftware/Brave-Browser",
            ),
            (Browser::Chromium, support.clone(), "Chromium"),
            (Browser::Firefox, support, "Firefox/Profiles"),
        ]);
    } else {
        let config = dirs::config_dir();
        let home = dirs::home_dir();
        all.extend([
            (Browser::Chrome, config.clone(), "google-chrome"),
            (Browser::Edge, config.clone(), "microsoft-edge"),
            (
                Browser::Brave,
                config.clone(),
                "BraveSoftware/Brave-Browser",
            ),
            (Browser::Chromium, config, "chromium"),
            (Browser::Firefox, home.clone(), ".mozilla/firefox"),
            (
                Browser::Firefox,
                home.clone(),
                "snap/firefox/common/.mozilla/firefox",
            ),
            (
                Browser::Firefox,
                home,
                ".var/app/org.mozilla.firefox/.mozilla/firefox",
            ),
        ]);
    }
    all.into_iter()
        .filter_map(|(browser, base, rest)| {
            let root = rest.split('/').fold(base?, |p, part| p.join(part));
            root.is_dir().then_some(BrowserDir { browser, root })
        })
        .collect()
}

/// Profile names and their folders. Links are not followed.
pub(super) fn profiles(dir: &BrowserDir) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(&dir.root) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
        // Chromium keeps much besides profiles here. Every Firefox folder is a profile.
        .filter(|(name, _)| {
            dir.browser == Browser::Firefox || name == "Default" || name.starts_with("Profile ")
        })
        .collect();
    out.sort();
    out
}

/// Which browsers have a process with one of `names`.
pub(super) fn among<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Browser> {
    let names: Vec<String> = names
        .map(|n| {
            let n = n.to_lowercase();
            n.strip_suffix(".exe").map(str::to_string).unwrap_or(n)
        })
        .collect();
    Browser::ALL
        .into_iter()
        .filter(|b| {
            b.process_names()
                .iter()
                .any(|p| names.iter().any(|n| n == p))
        })
        .collect()
}

/// The browsers that are open now. Only process names are read; nothing is stopped. If the
/// system will not say, every browser counts as open.
pub fn running() -> Vec<Browser> {
    let Ok(mut sys) = System::new() else {
        return Browser::ALL.to_vec();
    };
    if sys.refresh_processes(ProcessesToUpdate::All, true) == 0 {
        return Browser::ALL.to_vec();
    }
    let names: Vec<String> = sys
        .processes()
        .values()
        .map(|p| p.name().to_string_lossy().into_owned())
        .collect();
    among(names.iter().map(String::as_str))
}
