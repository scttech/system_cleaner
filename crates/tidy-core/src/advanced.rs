//! Rules a person may change under "Advanced settings".
//!
//! The line is deliberate: these are preferences, or ways to make Tidy *more* cautious.
//! Nothing here can widen what may be removed or make a removal harder to undo. A Review
//! category cannot be pre-selected, a Trash category cannot be made permanent, and
//! protected folders, link handling, the kept duplicate and the audit log are not
//! configurable at all.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::dupes::DupeOptions;
use crate::plan::DeleteMode;
use crate::targets::Target;
use crate::usage::FILES_PER_FOLDER;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedRules {
    /// Folder names the duplicate finder skips, in addition to the built-in ones.
    pub dupe_skip_folders: Vec<String>,
    /// Let the duplicate finder look inside folders whose name starts with a dot.
    pub dupe_search_dot_folders: bool,
    /// Let the duplicate finder look inside git project folders.
    pub dupe_search_repositories: bool,
    /// File extensions the duplicate finder ignores, without the dot.
    pub dupe_ignore_types: Vec<String>,
    /// Ids of Safe categories that should not be ticked after a scan.
    pub unticked: BTreeSet<String>,
    /// Ids of categories to move to the Trash instead of deleting permanently.
    pub trash_instead: BTreeSet<String>,
    /// How many of the largest files the disk space view lists.
    pub largest_files: usize,
}

impl Default for AdvancedRules {
    fn default() -> Self {
        Self {
            dupe_skip_folders: Vec::new(),
            dupe_search_dot_folders: false,
            dupe_search_repositories: false,
            dupe_ignore_types: Vec::new(),
            unticked: BTreeSet::new(),
            trash_instead: BTreeSet::new(),
            largest_files: FILES_PER_FOLDER,
        }
    }
}

/// Whether "move to the Trash instead" makes sense for a category. Emptying the Trash is
/// excluded: moving its contents to the Trash would do nothing.
pub fn can_use_trash(t: &Target) -> bool {
    t.mode == DeleteMode::PermanentCache
        && !t.needs_elevation
        && !t.id.ends_with("trash")
        && !t.id.ends_with("recycle-bin")
}

impl AdvancedRules {
    /// Tidies up typed-in values: trims them, drops ones that make no sense, and removes
    /// repeats.
    pub fn normalize(&mut self) {
        let is_name = |s: &str| !s.is_empty() && !s.contains(['/', '\\', '*', '?']);
        let mut seen = BTreeSet::new();
        self.dupe_skip_folders = std::mem::take(&mut self.dupe_skip_folders)
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| is_name(s) && seen.insert(s.to_lowercase()))
            .collect();
        let mut seen = BTreeSet::new();
        self.dupe_ignore_types = std::mem::take(&mut self.dupe_ignore_types)
            .into_iter()
            .map(|s| {
                s.trim()
                    .trim_start_matches('*')
                    .trim_start_matches('.')
                    .to_lowercase()
            })
            .filter(|s| is_name(s) && seen.insert(s.clone()))
            .collect();
        self.largest_files = self.largest_files.clamp(1, FILES_PER_FOLDER);
    }

    /// Applies the delete-mode choices. Only ever changes permanent deletion into a move
    /// to the Trash.
    pub fn apply_to_targets(&self, targets: &mut [Target]) {
        for t in targets {
            if self.trash_instead.contains(&t.id) && can_use_trash(t) {
                t.mode = DeleteMode::Trash;
            }
        }
    }

    pub fn apply_to_dupes(&self, options: &mut DupeOptions) {
        options
            .skip_dir_names
            .extend(self.dupe_skip_folders.iter().cloned());
        options.skip_dot_dirs = !self.dupe_search_dot_folders;
        options.skip_repositories = !self.dupe_search_repositories;
        options.ignore_extensions = self.dupe_ignore_types.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::Risk;

    fn target(id: &str, mode: DeleteMode) -> Target {
        Target::new(id, "Label", "Description", Risk::Safe, mode)
    }

    #[test]
    fn defaults_change_nothing() {
        let rules = AdvancedRules::default();
        let mut targets = [target("a", DeleteMode::PermanentCache)];
        rules.apply_to_targets(&mut targets);
        assert_eq!(targets[0].mode, DeleteMode::PermanentCache);

        let plain = DupeOptions::new(vec![]);
        let mut changed = plain.clone();
        rules.apply_to_dupes(&mut changed);
        assert_eq!(changed.skip_dir_names, plain.skip_dir_names);
        assert!(changed.skip_dot_dirs);
        assert!(changed.skip_repositories);
        assert!(changed.ignore_extensions.is_empty());
    }

    #[test]
    fn delete_modes_can_only_become_more_cautious() {
        let mut targets = [
            target("cache", DeleteMode::PermanentCache),
            target("logs", DeleteMode::Trash),
            target("win.recycle-bin", DeleteMode::PermanentCache),
            target("linux.trash", DeleteMode::PermanentCache),
        ];
        let rules = AdvancedRules {
            trash_instead: targets.iter().map(|t| t.id.clone()).collect(),
            ..Default::default()
        };
        rules.apply_to_targets(&mut targets);
        let modes: Vec<_> = targets.iter().map(|t| t.mode).collect();
        use DeleteMode::{PermanentCache, Trash};
        assert_eq!(modes, [Trash, Trash, PermanentCache, PermanentCache]);
    }

    #[test]
    fn typed_values_are_tidied() {
        let mut r = AdvancedRules {
            dupe_skip_folders: [" Backups ", "backups", "", "a/b", "c\\d", "Old"]
                .map(String::from)
                .to_vec(),
            dupe_ignore_types: ["*.DLL", ".dll", "jar", "tar.gz", "*", "a/b"]
                .map(String::from)
                .to_vec(),
            largest_files: 5000,
            ..Default::default()
        };
        r.normalize();
        assert_eq!(r.dupe_skip_folders, ["Backups", "Old"]);
        assert_eq!(r.dupe_ignore_types, ["dll", "jar", "tar.gz"]);
        assert_eq!(r.largest_files, FILES_PER_FOLDER);
    }

    #[test]
    fn a_settings_file_without_these_rules_gets_the_defaults() {
        let r: AdvancedRules = serde_json::from_str("{}").unwrap();
        assert_eq!(r, AdvancedRules::default());
    }
}
