//! Declarative cleanup targets. A [`Target`] says *where* to look and *what qualifies*;
//! it never deletes anything. Built-in targets per OS live in `platform/` and are built
//! from a [`Locations`] value so tests can substitute fake directories.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};

use crate::plan::{DeleteMode, Impact, RebuildCost, Risk};
use crate::platform;

mod browsers;
pub(crate) mod devtools;
mod impact;
pub(crate) use browsers::{browser_cache_target, chromium_roots, firefox_roots};

pub(crate) const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Well-known directories, resolved once. Fields that only exist on Windows are `None`
/// elsewhere.
#[derive(Debug, Clone)]
pub struct Locations {
    pub home: PathBuf,
    /// Per-user cache directory (`~/.cache`, `~/Library/Caches`, `%LOCALAPPDATA%`).
    pub cache: PathBuf,
    /// Per-user, machine-local data (`~/.local/share`, `~/Library/Application Support`,
    /// `%LOCALAPPDATA%`).
    pub local_data: PathBuf,
    /// Per-user roaming data (`%APPDATA%` on Windows).
    pub data: PathBuf,
    pub temp: PathBuf,
    pub program_data: Option<PathBuf>,
    pub system_root: Option<PathBuf>,
    pub system_drive: Option<PathBuf>,
}

impl Locations {
    /// Detects the real locations for the current user. `None` if there is no home directory.
    pub fn detect() -> Option<Self> {
        let home = dirs::home_dir()?;
        let env_path = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let on_windows = cfg!(windows);
        Some(Self {
            cache: dirs::cache_dir()?,
            local_data: dirs::data_local_dir()?,
            data: dirs::data_dir()?,
            temp: std::env::temp_dir(),
            program_data: env_path("ProgramData").filter(|_| on_windows),
            system_root: env_path("SystemRoot").filter(|_| on_windows),
            system_drive: env_path("SystemDrive")
                .map(|d| PathBuf::from(format!("{}\\", d.display())))
                .filter(|_| on_windows),
            home,
        })
    }
}

/// Which file names qualify. Matches against the file name only, case-insensitively.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    include: Option<GlobSet>,
}

impl Filter {
    /// Every file qualifies.
    pub fn any() -> Self {
        Self::default()
    }

    /// Only files whose name matches one of `patterns` qualify.
    ///
    /// # Panics
    /// If a pattern is not a valid glob. Patterns are compile-time constants, and the
    /// built-in target tests construct every one of them.
    pub fn only<I, S>(patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut b = GlobSetBuilder::new();
        for p in patterns {
            let glob = GlobBuilder::new(p.as_ref())
                .case_insensitive(true)
                .build()
                .expect("invalid built-in glob pattern");
            b.add(glob);
        }
        Self {
            include: Some(b.build().expect("invalid built-in glob set")),
        }
    }

    pub fn matches(&self, file_name: &OsStr) -> bool {
        match &self.include {
            None => true,
            Some(set) => set.is_match(Path::new(file_name)),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Target {
    pub id: String,
    pub label: String,
    pub description: String,
    pub risk: Risk,
    pub mode: DeleteMode,
    /// Allow-listed roots. Only entries strictly beneath a root are ever candidates.
    pub roots: Vec<PathBuf>,
    /// Directories skipped during the walk because another target owns them. A directory
    /// that contains an excluded one is never reported as a whole.
    pub excludes: Vec<PathBuf>,
    pub filter: Filter,
    /// Files modified more recently than this are left alone.
    pub min_age: Option<Duration>,
    /// Only count entries owned by the current user (shared directories such as `/tmp`).
    pub owner_only: bool,
    /// What to expect after cleaning (rebuild cost and side effects).
    pub impact: Option<Impact>,
    /// Needs administrator rights. Defined for completeness; v1 never scans these.
    pub needs_elevation: bool,
}

impl Target {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        description: impl Into<String>,
        risk: Risk,
        mode: DeleteMode,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            description: description.into(),
            risk,
            mode,
            roots: Vec::new(),
            excludes: Vec::new(),
            filter: Filter::any(),
            min_age: None,
            owner_only: false,
            impact: None,
            needs_elevation: false,
        }
    }

    pub fn with_roots(mut self, roots: impl IntoIterator<Item = PathBuf>) -> Self {
        self.roots = roots
            .into_iter()
            .map(platform::normalize_separators)
            .collect();
        self
    }

    pub fn with_excludes(mut self, excludes: impl IntoIterator<Item = PathBuf>) -> Self {
        self.excludes = excludes
            .into_iter()
            .map(platform::normalize_separators)
            .collect();
        self
    }

    pub fn with_filter(mut self, filter: Filter) -> Self {
        self.filter = filter;
        self
    }

    pub fn with_min_age(mut self, age: Duration) -> Self {
        self.min_age = Some(age);
        self
    }

    pub fn with_impact(mut self, rebuild: RebuildCost, note: impl Into<String>) -> Self {
        self.impact = Some(Impact {
            rebuild,
            note: note.into(),
            warning: None,
        });
        self
    }

    /// Adds a prominent warning to this target's impact (call after `with_impact`).
    pub fn with_warning(mut self, warning: impl Into<String>) -> Self {
        if let Some(impact) = &mut self.impact {
            impact.warning = Some(warning.into());
        }
        self
    }

    pub fn owner_only(mut self) -> Self {
        self.owner_only = true;
        self
    }

    pub fn needs_elevation(mut self) -> Self {
        self.needs_elevation = true;
        self
    }
}

/// The built-in targets for the current OS.
pub fn builtin(loc: &Locations) -> Vec<Target> {
    let mut targets = platform::builtin_targets(loc);
    for t in &mut targets {
        if t.impact.is_none() {
            t.impact = impact::lookup(&t.id);
        }
    }
    targets
}

#[cfg(test)]
mod tests;
