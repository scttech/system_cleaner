//! Read-only insights: honest facts about things other "optimizers" sell fear about.
//!
//! Nothing here changes anything. Tidy does not clean the registry and does not stop
//! processes or "free RAM"; these reports exist to show what is actually there, and what
//! it does and does not mean for speed.

pub mod leftovers;
pub mod memory;
pub mod programs;
pub mod registry;
pub mod shortcuts;

/// True only if the OS says the path is *not found*. A path we are merely not allowed to
/// look at (for example under `C:\Windows\SystemApps`) is not "missing": calling it
/// dangling or broken would be a false accusation.
pub(crate) fn definitely_missing(path: &std::path::Path) -> bool {
    matches!(std::fs::metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}
