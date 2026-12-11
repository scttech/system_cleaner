//! Tidy core: all cleanup logic. Must never depend on Tauri or any UI crate.

pub mod advanced;
pub mod audit;
pub mod clean;
pub mod crash;
pub mod datadir;
pub mod dupes;
pub mod insights;
pub mod inuse;
pub mod issues;
pub mod journal;
pub mod leftover_clean;
pub mod oldfiles;
pub mod plan;
mod platform;
pub mod preview;
pub mod privacy;
pub mod regclean;
pub mod safety;
pub mod scan;
pub mod schedule;
pub mod settings;
pub mod shortcut_clean;
pub mod startup;
pub mod summary;
pub mod system_clean;
pub mod targets;
#[cfg(test)]
mod testutil;
pub mod undo;
pub mod usage;

/// Crate version, for display in the CLI and GUI.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        assert!(!VERSION.is_empty());
    }
}
