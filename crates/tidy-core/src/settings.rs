//! Stored preferences and the first-run disclaimer record. Shared by the CLI and the GUI so
//! neither has its own copy of this logic.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::advanced::AdvancedRules;
use crate::plan::PlanPath;
use crate::scan::AgePolicy;
use crate::schedule::ScheduleSettings;

/// Bump when the disclaimer text changes: everyone is asked to accept it again.
pub const DISCLAIMER_VERSION: u32 = 2;

pub const DISCLAIMER_TITLE: &str = "Important: please read.";

/// The full first-run notice (see docs/SAFETY.md).
pub const DISCLAIMER_PARAGRAPHS: &[&str] = &[
    "This software is provided \"AS IS\", without warranty of any kind, express or implied, including but not limited to warranties of merchantability, fitness for a particular purpose, and non-infringement. There is no guarantee that it will be error-free or that it will not remove files you wanted to keep.",
    "You use this software entirely at your own risk. The authors and contributors are not liable for any loss of data, system instability, or other damages arising from its use.",
    "Tidy is designed to be cautious. It previews changes before making them and, where possible, sends items to your Trash or Recycle Bin. Some items, such as caches and temporary files, are deleted permanently. Still, you are responsible for reviewing what it proposes and for keeping backups of anything important.",
];

pub const DISCLAIMER_CHECKBOX: &str =
    "I have read and understand this notice and agree to use Tidy at my own risk.";

/// The one-line form used in About and footers.
pub const DISCLAIMER_SHORT: &str = "Provided \"AS IS\" with no warranty or guarantee. Use at your own risk. Review all changes before cleaning and keep backups of important data.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acceptance {
    pub version: u32,
    /// RFC 3339, UTC.
    pub accepted_at: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub disclaimer: Option<Acceptance>,
    pub theme: Theme,
    /// Show and scan Advanced targets.
    pub show_advanced: bool,
    /// Minimum age for every target, in seconds; `None` keeps each target's own default.
    pub min_age_all_secs: Option<u64>,
    /// Minimum age per target id, in seconds.
    pub min_age_secs: BTreeMap<String, u64>,
    /// Folders and files that are never put in a cleanup plan.
    pub exclusions: Vec<PlanPath>,
    /// Skip files that another program has open.
    pub detect_in_use: bool,
    /// Changes to the internal rules.
    pub advanced: AdvancedRules,
    /// Scheduled scans and email reports.
    pub schedule: ScheduleSettings,
    /// Ask for a newer version each time the app starts. Off unless turned on.
    pub check_updates: bool,
    /// Offer the system cleanups that need administrator rights. Off unless turned on.
    pub system_cleanup: bool,
}

/// Not derived: a settings file that lacks a field must get the *cautious* value (in-use
/// detection on), not the type's zero value.
impl Default for Settings {
    fn default() -> Self {
        Self {
            disclaimer: None,
            theme: Theme::System,
            show_advanced: false,
            min_age_all_secs: None,
            min_age_secs: BTreeMap::new(),
            exclusions: Vec::new(),
            detect_in_use: true,
            advanced: AdvancedRules::default(),
            schedule: ScheduleSettings::default(),
            check_updates: false,
            system_cleanup: false,
        }
    }
}

impl Settings {
    pub fn new() -> Self {
        Self::default()
    }

    /// True if the person has accepted the *current* disclaimer text.
    pub fn disclaimer_accepted(&self) -> bool {
        self.disclaimer
            .as_ref()
            .is_some_and(|a| a.version == DISCLAIMER_VERSION)
    }

    pub fn accept_disclaimer(&mut self) {
        self.disclaimer = Some(Acceptance {
            version: DISCLAIMER_VERSION,
            accepted_at: OffsetDateTime::now_utc()
                .format(&Rfc3339)
                .unwrap_or_else(|_| "unknown".into()),
        });
    }

    pub fn age_policy(&self) -> AgePolicy {
        AgePolicy {
            all: self.min_age_all_secs.map(Duration::from_secs),
            per_target: self
                .min_age_secs
                .iter()
                .map(|(k, v)| (k.clone(), Duration::from_secs(*v)))
                .collect(),
        }
    }

    /// Whether `path` is inside (or is) an excluded location.
    pub fn is_excluded(&self, path: &Path) -> bool {
        self.exclusions.iter().any(|e| path.starts_with(&e.0))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("settings I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("settings could not be serialized: {0}")]
    Json(#[from] serde_json::Error),
    #[error("could not determine the application data directory")]
    NoDataDir,
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    path: PathBuf,
}

impl SettingsStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn open_default() -> Result<Self, SettingsError> {
        Ok(Self::open(
            crate::datadir::current()
                .ok_or(SettingsError::NoDataDir)?
                .join("settings.json"),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The saved settings, or the defaults if there are none or the file is unreadable
    /// (an unreadable file is never overwritten until the next explicit save).
    pub fn load(&self) -> Settings {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes through a temporary file so a crash cannot leave half a file behind.
    pub fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(settings)?)?;
        fs::rename(tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_cautious() {
        let s = Settings::new();
        assert!(!s.disclaimer_accepted());
        assert!(!s.show_advanced);
        assert!(s.detect_in_use);
        assert!(!s.system_cleanup);
        assert_eq!(s.theme, Theme::System);
        assert_eq!(s.age_policy(), AgePolicy::default());
    }

    #[test]
    fn acceptance_is_tied_to_the_disclaimer_version() {
        let mut s = Settings::new();
        s.accept_disclaimer();
        assert!(s.disclaimer_accepted());
        assert!(s.disclaimer.as_ref().unwrap().accepted_at.contains('T'));
        s.disclaimer.as_mut().unwrap().version = DISCLAIMER_VERSION - 1;
        assert!(
            !s.disclaimer_accepted(),
            "an older version must be re-accepted"
        );
    }

    #[test]
    fn save_and_load_round_trip_without_leaving_temp_files() {
        let d = tempfile::tempdir().unwrap();
        let store = SettingsStore::open(d.path().join("sub/settings.json"));
        assert_eq!(store.load(), Settings::new(), "missing file means defaults");
        let mut s = Settings::new();
        s.accept_disclaimer();
        s.theme = Theme::Dark;
        s.show_advanced = true;
        s.min_age_all_secs = Some(3600);
        s.min_age_secs.insert("dev.npm".into(), 0);
        s.exclusions.push(PathBuf::from("/keep/me").into());
        store.save(&s).unwrap();
        assert_eq!(store.load(), s);
        assert_eq!(fs::read_dir(d.path().join("sub")).unwrap().count(), 1);
    }

    #[test]
    fn corrupt_or_partial_files_fall_back_safely() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.json");
        fs::write(&p, "{ not json").unwrap();
        let store = SettingsStore::open(&p);
        assert_eq!(store.load(), Settings::new());
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "{ not json",
            "load never rewrites"
        );
        // Unknown or missing fields are tolerated (older and newer files).
        fs::write(&p, r#"{"theme":"dark","future_field":1}"#).unwrap();
        let s = store.load();
        assert_eq!(s.theme, Theme::Dark);
        assert!(!s.disclaimer_accepted());
        assert!(
            s.detect_in_use,
            "a missing field must not turn in-use detection off"
        );
    }

    #[test]
    fn age_policy_and_exclusions_map_through() {
        let mut s = Settings::new();
        s.min_age_all_secs = Some(60);
        s.min_age_secs.insert("a".into(), 0);
        let p = s.age_policy();
        assert_eq!(p.all, Some(Duration::from_secs(60)));
        assert_eq!(p.per_target["a"], Duration::ZERO);
        s.exclusions.push(PathBuf::from("/x/y").into());
        assert!(s.is_excluded(Path::new("/x/y")));
        assert!(s.is_excluded(Path::new("/x/y/z")));
        assert!(!s.is_excluded(Path::new("/x/yz")));
    }

    #[test]
    fn disclaimer_text_matches_the_safety_doc() {
        for p in DISCLAIMER_PARAGRAPHS {
            let doc = include_str!("../../../docs/SAFETY.md");
            // The doc marks the key phrases in bold; compare without the markup.
            let doc = doc.replace("**", "");
            assert!(doc.contains(p.split(". ").next().unwrap()), "{p}");
        }
    }
}
