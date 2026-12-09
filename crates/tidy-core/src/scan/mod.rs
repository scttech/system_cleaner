//! The read-only junk scanner. It walks each target's roots in parallel and reports what
//! *could* be cleaned. It never modifies anything.
//!
//! Honest numbers: an item is only reported if the safety layer would authorize it, and a
//! directory is only reported as a single item when *everything* inside it qualifies
//! (otherwise its qualifying children are reported individually). Sizes are logical file
//! sizes, not allocated disk blocks.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::inuse::InUseChecker;
use crate::plan::{DeleteMode, Risk, ScanCategory, ScanItem, ScanResult, SkippedTarget};
use crate::safety::{self, Action, Intent, Policy};
use crate::targets::Target;

mod walk;
use walk::Walker;

#[cfg(test)]
mod tests;

/// Cooperative cancellation, checked throughout the walk. Clones share one flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// A progress snapshot. Called from worker threads, so implementations must be cheap and
/// thread-safe. `bytes_found` counts only qualifying files.
#[derive(Debug, Clone, Copy)]
pub struct Progress<'a> {
    pub target_id: &'a str,
    pub files_seen: u64,
    pub bytes_found: u64,
    pub current_path: &'a Path,
}

/// Receives progress from a scan. Shared by the CLI and the Tauri adapter.
pub trait ProgressSink: Sync {
    fn on_progress(&self, progress: &Progress<'_>);
}

impl<F> ProgressSink for F
where
    F: for<'a> Fn(&Progress<'a>) + Sync,
{
    fn on_progress(&self, progress: &Progress<'_>) {
        self(progress)
    }
}

/// A sink that ignores everything.
pub struct NullSink;

impl ProgressSink for NullSink {
    fn on_progress(&self, _: &Progress<'_>) {}
}

/// How old a file must be before it qualifies. Serializable so the GUI can persist it as a
/// setting.
///
/// Precedence for a target: its entry in `per_target`, else `all`, else the target's own
/// default. `Duration::ZERO` means "no age requirement" (aggressive; in-use detection and
/// the executor's checks still apply).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgePolicy {
    pub all: Option<Duration>,
    pub per_target: BTreeMap<String, Duration>,
}

impl AgePolicy {
    pub fn effective(&self, target: &Target) -> Option<Duration> {
        self.per_target
            .get(&target.id)
            .copied()
            .or(self.all)
            .or(target.min_age)
    }
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// Include `Advanced` targets (hidden unless enabled in Settings).
    pub include_advanced: bool,
    pub ages: AgePolicy,
    /// Skip files another process has open. On by default.
    pub detect_in_use: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            include_advanced: false,
            ages: AgePolicy::default(),
            detect_in_use: true,
        }
    }
}

/// The result of re-checking one planned item against its target's rules.
pub(crate) enum Eligibility {
    Eligible {
        bytes: u64,
    },
    /// Something inside is held open by another program.
    InUse,
    /// Fails a rule; the string says which kind of rule in plain words.
    No(String),
}

/// Re-checks a single item (a file or a directory) against the target's *current* rules:
/// age, name filter, excluded folders, ownership, links, readability and in-use. The
/// executor calls this right before acting, so a plan file can never widen what is
/// deletable beyond what a scan would offer.
pub(crate) fn check_item(
    now: SystemTime,
    target: &Target,
    path: &Path,
    ages: &AgePolicy,
    in_use: Option<&InUseChecker>,
    cancel: &CancelToken,
) -> Eligibility {
    Walker::new(
        now,
        target,
        ages.effective(target),
        in_use,
        &NullSink,
        cancel,
    )
    .check_path(path)
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("scan was cancelled")]
    Cancelled,
}

/// Scans `targets`, returning only what the safety layer would allow to be cleaned.
pub fn scan(
    targets: &[Target],
    policy: &Policy,
    options: &ScanOptions,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<ScanResult, ScanError> {
    scan_at(SystemTime::now(), targets, policy, options, sink, cancel)
}

/// As [`scan`], with an explicit "now" so age rules are testable.
pub(crate) fn scan_at(
    now: SystemTime,
    targets: &[Target],
    policy: &Policy,
    options: &ScanOptions,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<ScanResult, ScanError> {
    let mut result = ScanResult::default();
    let in_use = options.detect_in_use.then(InUseChecker::new);
    for target in targets {
        if cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        let skip = |reason: String| SkippedTarget {
            target_id: target.id.clone(),
            label: target.label.clone(),
            reason,
        };
        if target.needs_elevation {
            result.skipped_targets.push(skip(
                "needs administrator rights, which Tidy does not use yet".into(),
            ));
            continue;
        }
        if target.risk == Risk::Advanced && !options.include_advanced {
            result
                .skipped_targets
                .push(skip("advanced targets are disabled".into()));
            continue;
        }
        match scan_target(now, target, policy, options, in_use.as_ref(), sink, cancel)? {
            TargetScan::Category(c) => result.categories.push(c),
            TargetScan::NotPresent => {}
            TargetScan::Refused(reason) => result.skipped_targets.push(skip(reason)),
        }
    }
    Ok(result)
}

enum TargetScan {
    Category(ScanCategory),
    /// None of the target's roots exist on this machine (e.g. a browser that is not installed).
    NotPresent,
    Refused(String),
}

fn scan_target(
    now: SystemTime,
    target: &Target,
    policy: &Policy,
    options: &ScanOptions,
    in_use: Option<&InUseChecker>,
    sink: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<TargetScan, ScanError> {
    // Validate every root before walking anything.
    let mut roots = Vec::new();
    let mut refusals = Vec::new();
    for root in target.roots.iter().filter(|r| r.exists()) {
        match safety::check_root(root, policy) {
            Ok(()) => roots.push(root.clone()),
            Err(reason) => refusals.push(format!("{}: {reason}", root.display())),
        }
    }
    if roots.is_empty() {
        return Ok(if refusals.is_empty() {
            TargetScan::NotPresent
        } else {
            TargetScan::Refused(format!("root refused by safety: {}", refusals.join("; ")))
        });
    }

    let walker = Walker::new(
        now,
        target,
        options.ages.effective(target),
        in_use,
        sink,
        cancel,
    );
    let mut candidates: Vec<ScanItem> = Vec::new();
    for root in &roots {
        candidates.extend(walker.scan_root(root));
        if cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
    }
    walker.report_done(roots.last().map_or(Path::new(""), |r| r.as_path()));

    // Only report what could really be cleaned: re-check every item with the same gate
    // the executor will use.
    let action = match target.mode {
        DeleteMode::PermanentCache => Action::Delete,
        DeleteMode::Trash => Action::Trash,
    };
    let intent = Intent {
        action,
        roots: &roots,
    };
    let (mut items, refused): (Vec<_>, Vec<_>) = candidates
        .into_par_iter()
        .partition(|item| safety::authorize(&item.path, &intent, policy).is_ok());
    items.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(TargetScan::Category(ScanCategory {
        target_id: target.id.clone(),
        label: target.label.clone(),
        description: target.description.clone(),
        risk: target.risk,
        mode: target.mode,
        impact: target.impact.clone(),
        items,
        skipped_entries: walker.skipped(),
        refused_items: refused.len() as u64,
        in_use_files: walker.in_use_files(),
        in_use_bytes: walker.in_use_bytes(),
    }))
}

pub(crate) fn unix_secs(t: SystemTime) -> Option<i64> {
    t.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
}
