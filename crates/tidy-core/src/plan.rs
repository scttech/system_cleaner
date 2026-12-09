//! Data model for the scan -> plan -> report flow. Everything here is serde-serializable
//! so it can cross the CLI (JSON files) and Tauri (IPC) boundaries unchanged.
//!
//! None of these types grants any permission to touch files; that only comes from
//! [`crate::safety::authorize`] at execution time.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::platform;

/// Serde support for paths that may not be valid Unicode.
///
/// A normal path is a plain JSON string. A path that is not valid Unicode (rare, but real:
/// a Windows file name with a lone surrogate) is `{"raw": [..]}` holding the OS's code
/// units (UTF-16 units on Windows, bytes on Unix), so it round-trips exactly. A raw path
/// is only meaningful on the OS family that produced it.
pub(crate) mod path_serde {
    use super::*;
    use serde::{Deserializer, Serializer};

    #[derive(Serialize)]
    struct RawOut {
        raw: Vec<u32>,
    }

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Text(String),
        Raw { raw: Vec<u32> },
    }

    pub fn serialize<S: Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
        match path.to_str() {
            Some(text) => s.serialize_str(text),
            None => RawOut {
                raw: platform::os_str_to_units(path.as_os_str()),
            }
            .serialize(s),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PathBuf, D::Error> {
        match Repr::deserialize(d)? {
            Repr::Text(t) => Ok(PathBuf::from(t)),
            Repr::Raw { raw } => platform::units_to_os_string(&raw)
                .map(PathBuf::from)
                .ok_or_else(|| serde::de::Error::custom("raw path is not valid on this OS")),
        }
    }
}

/// Code units of `path` if it is not valid Unicode (see [`path_serde`]), else `None`.
pub(crate) fn raw_units(path: &Path) -> Option<Vec<u32>> {
    path.to_str()
        .is_none()
        .then(|| platform::os_str_to_units(path.as_os_str()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Regenerable cache/temp data. Pre-selected.
    Safe,
    /// Likely fine, but worth a look. Not pre-selected.
    Review,
    /// Could affect behavior. Hidden unless enabled in Settings.
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    /// Pure cache: may be deleted permanently.
    PermanentCache,
    /// Everything else goes to the Trash / Recycle Bin.
    Trash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanItem {
    #[serde(with = "path_serde")]
    pub path: PathBuf,
    pub bytes: u64,
    /// Last-modified time, seconds since the Unix epoch, if known.
    pub modified_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCategory {
    pub target_id: String,
    pub label: String,
    pub description: String,
    pub risk: Risk,
    pub mode: DeleteMode,
    pub items: Vec<ScanItem>,
    /// Entries the scanner could not or would not count: unreadable, links, special files.
    #[serde(default)]
    pub skipped_entries: u64,
    /// Items the safety layer refused; they are left out of `items` and the totals.
    #[serde(default)]
    pub refused_items: u64,
    /// Files skipped because another process has them open.
    #[serde(default)]
    pub in_use_files: u64,
    /// Total size of the files counted in `in_use_files`.
    #[serde(default)]
    pub in_use_bytes: u64,
}

impl ScanCategory {
    pub fn total_bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }
}

/// A target the scan did not walk, and why. Reported so the user is never left
/// wondering why something is missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedTarget {
    pub target_id: String,
    pub label: String,
    pub reason: String,
}

/// Output of a read-only scan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanResult {
    pub categories: Vec<ScanCategory>,
    #[serde(default)]
    pub skipped_targets: Vec<SkippedTarget>,
}

impl ScanResult {
    pub fn total_bytes(&self) -> u64 {
        self.categories.iter().map(ScanCategory::total_bytes).sum()
    }

    pub fn item_count(&self) -> usize {
        self.categories.iter().map(|c| c.items.len()).sum()
    }
}

pub const PLAN_VERSION: u32 = 1;

/// One approved item. The delete mode and allow-listed roots are deliberately *not*
/// stored here: they are looked up from the built-in target definition at execution
/// time, so editing a plan file cannot widen what may be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub target_id: String,
    #[serde(with = "path_serde")]
    pub path: PathBuf,
    /// Size at scan time. Informational only.
    pub bytes: u64,
}

/// The subset of a scan the user approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanPlan {
    pub version: u32,
    pub items: Vec<PlanItem>,
}

impl CleanPlan {
    /// Builds a plan from the items for which `include` returns true.
    pub fn from_scan(
        scan: &ScanResult,
        include: impl Fn(&ScanCategory, &ScanItem) -> bool,
    ) -> Self {
        let items = scan
            .categories
            .iter()
            .flat_map(|c| {
                let include = &include;
                c.items
                    .iter()
                    .filter(move |i| include(c, i))
                    .map(move |i| PlanItem {
                        target_id: c.target_id.clone(),
                        path: i.path.clone(),
                        bytes: i.bytes,
                    })
            })
            .collect();
        Self {
            version: PLAN_VERSION,
            items,
        }
    }

    /// The default selection: only `Safe` categories, matching the UI's pre-selection.
    pub fn default_selection(scan: &ScanResult) -> Self {
        Self::from_scan(scan, |c, _| c.risk == Risk::Safe)
    }

    pub fn total_bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Done,
    SkippedInUse,
    RefusedBySafety { reason: String },
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemReport {
    pub target_id: String,
    #[serde(with = "path_serde")]
    pub path: PathBuf,
    pub bytes: u64,
    pub outcome: Outcome,
}

/// Result of executing a plan.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanReport {
    pub items: Vec<ItemReport>,
}

impl CleanReport {
    pub fn freed_bytes(&self) -> u64 {
        self.sum_where(|o| matches!(o, Outcome::Done))
    }

    pub fn skipped_bytes(&self) -> u64 {
        self.sum_where(|o| !matches!(o, Outcome::Done))
    }

    pub fn skipped_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| !matches!(i.outcome, Outcome::Done))
            .count()
    }

    fn sum_where(&self, f: impl Fn(&Outcome) -> bool) -> u64 {
        self.items
            .iter()
            .filter(|i| f(&i.outcome))
            .map(|i| i.bytes)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, bytes: u64) -> ScanItem {
        ScanItem {
            path: path.into(),
            bytes,
            modified_unix: None,
        }
    }

    fn category(id: &str, risk: Risk, items: Vec<ScanItem>) -> ScanCategory {
        ScanCategory {
            target_id: id.into(),
            label: id.into(),
            description: String::new(),
            risk,
            mode: DeleteMode::Trash,
            items,
            skipped_entries: 0,
            refused_items: 0,
            in_use_files: 0,
            in_use_bytes: 0,
        }
    }

    fn scan() -> ScanResult {
        ScanResult {
            categories: vec![
                category(
                    "cache",
                    Risk::Safe,
                    vec![item("/c/1", 100), item("/c/2", 50)],
                ),
                category("logs", Risk::Review, vec![item("/l/1", 25)]),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn totals() {
        let s = scan();
        assert_eq!(s.total_bytes(), 175);
        assert_eq!(s.item_count(), 3);
        assert_eq!(s.categories[0].total_bytes(), 150);
    }

    #[test]
    fn default_selection_is_safe_only() {
        let plan = CleanPlan::default_selection(&scan());
        assert_eq!(plan.items.len(), 2);
        assert!(plan.items.iter().all(|i| i.target_id == "cache"));
        assert_eq!(plan.total_bytes(), 150);
        assert_eq!(plan.version, PLAN_VERSION);
    }

    #[test]
    fn per_item_selection() {
        let plan = CleanPlan::from_scan(&scan(), |_, i| i.path.ends_with("2") || i.bytes == 25);
        let paths: Vec<_> = plan.items.iter().map(|i| i.path.clone()).collect();
        assert_eq!(paths, [PathBuf::from("/c/2"), PathBuf::from("/l/1")]);
    }

    #[test]
    fn ordinary_paths_serialize_as_plain_strings() {
        let item = item("/c/1", 1);
        let v = serde_json::to_value(&item).unwrap();
        assert_eq!(v["path"], "/c/1");
        assert_eq!(serde_json::from_value::<ScanItem>(v).unwrap(), item);
    }

    #[test]
    fn non_unicode_paths_round_trip_exactly() {
        let odd = PathBuf::from("/base").join(crate::testutil::non_unicode_name());
        assert!(odd.to_str().is_none());
        let plan = CleanPlan {
            version: PLAN_VERSION,
            items: vec![PlanItem {
                target_id: "t".into(),
                path: odd.clone(),
                bytes: 3,
            }],
        };
        let json = serde_json::to_string(&plan).unwrap();
        assert!(json.contains(r#""raw":["#), "{json}");
        let back: CleanPlan = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items[0].path, odd);
        assert!(raw_units(&odd).is_some());
        assert!(raw_units(Path::new("/plain")).is_none());
    }

    #[test]
    fn raw_units_out_of_range_for_this_os_are_rejected() {
        // 0x110000 is neither a UTF-16 unit nor a byte.
        let json = r#"{"target_id":"t","path":{"raw":[1114112]},"bytes":1}"#;
        assert!(serde_json::from_str::<PlanItem>(json).is_err());
    }

    #[test]
    fn plan_round_trips_through_json() {
        let plan = CleanPlan::default_selection(&scan());
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(serde_json::from_str::<CleanPlan>(&json).unwrap(), plan);
    }

    #[test]
    fn report_totals_and_serialization() {
        let mk = |bytes, outcome| ItemReport {
            target_id: "t".into(),
            path: "/p".into(),
            bytes,
            outcome,
        };
        let report = CleanReport {
            items: vec![
                mk(100, Outcome::Done),
                mk(40, Outcome::SkippedInUse),
                mk(
                    10,
                    Outcome::RefusedBySafety {
                        reason: "protected".into(),
                    },
                ),
            ],
        };
        assert_eq!(report.freed_bytes(), 100);
        assert_eq!(report.skipped_bytes(), 50);
        assert_eq!(report.skipped_count(), 2);
        let json = serde_json::to_string(&report).unwrap();
        assert!(json.contains(r#""status":"refused_by_safety""#));
        assert_eq!(serde_json::from_str::<CleanReport>(&json).unwrap(), report);
    }
}
