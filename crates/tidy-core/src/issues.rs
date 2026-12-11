//! Problems worth telling someone about, beyond space that can be freed.
//!
//! Gathers what the read-only reports already find, for the scheduled scan. Nothing here
//! changes anything. Programs are named, but files and folders never are, because this
//! ends up in email.

use serde::{Deserialize, Serialize};

use crate::insights::registry::RefKind;
use crate::insights::{programs, registry, shortcuts};
use crate::settings::Settings;
use crate::startup;

/// One kind of problem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub title: String,
    /// Names of the programs concerned, where that helps.
    pub details: Vec<String>,
    /// What the person can do about it.
    pub advice: String,
    /// Harmless: worth listing, not worth an email by itself.
    pub minor: bool,
}

/// What the individual checks found.
#[derive(Debug, Default)]
pub struct Findings {
    /// Names of startup entries, still turned on, whose program is gone.
    pub dead_startup: Vec<String>,
    /// Names of programs that left a folder behind.
    pub leftovers: Vec<String>,
    /// For each program installed more than once, the names of its installations.
    pub several_versions: Vec<Vec<String>>,
    pub broken_shortcuts: usize,
    pub stale_registry: usize,
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Turns findings into the list shown to the person. Empty findings give nothing.
pub fn describe(f: Findings) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut add = |n: usize, title: String, details: Vec<String>, advice: &str, minor| {
        if n > 0 {
            out.push(Issue {
                title,
                details,
                advice: advice.into(),
                minor,
            });
        }
    };
    let n = f.dead_startup.len();
    add(
        n,
        count(
            n,
            "startup entry points to a program that is gone",
            "startup entries point to programs that are gone",
        ),
        f.dead_startup,
        "Turn them off or remove them on the Startup screen.",
        false,
    );
    let n = f.leftovers.len();
    add(
        n,
        count(
            n,
            "uninstalled program left a folder behind",
            "uninstalled programs left folders behind",
        ),
        f.leftovers,
        "Review them on the Startup screen.",
        false,
    );
    let n = f.several_versions.len();
    add(
        n,
        count(
            n,
            "program is installed in more than one version",
            "programs are installed in more than one version",
        ),
        f.several_versions
            .iter()
            .map(|names| names.join(", "))
            .collect(),
        "If you only need the newest, uninstall the others.",
        false,
    );
    let n = f.broken_shortcuts;
    add(
        n,
        count(n, "shortcut is broken", "shortcuts are broken"),
        Vec::new(),
        "Remove them on the Shortcuts screen.",
        false,
    );
    let n = f.stale_registry;
    add(
        n,
        count(
            n,
            "registry entry points to something that is gone",
            "registry entries point to things that are gone",
        ),
        Vec::new(),
        "These are harmless and do not slow your computer down.",
        true,
    );
    out
}

/// Runs every check on this computer. A check that does not apply here, or fails, finds
/// nothing.
pub fn on_this_computer(settings: &Settings) -> Vec<Issue> {
    let entries = startup::backend()
        .and_then(|b| b.list().ok())
        .unwrap_or_default();
    let programs = programs::report(&entries);
    describe(Findings {
        dead_startup: entries
            .iter()
            .filter(|e| e.enabled && programs.missing.contains(&e.id))
            .map(|e| e.name.clone())
            .collect(),
        leftovers: programs
            .leftovers
            .iter()
            .filter(|l| !settings.is_excluded(l.folder.as_ref()))
            .map(|l| l.name.clone())
            .collect(),
        several_versions: programs
            .several_versions
            .iter()
            .map(|g| g.iter().map(|p| p.name.clone()).collect())
            .collect(),
        broken_shortcuts: shortcuts::report().map_or(0, |r| {
            r.broken
                .iter()
                .filter(|b| b.removable && !settings.is_excluded(&b.shortcut.0))
                .count()
        }),
        // Startup entries are already covered above.
        stale_registry: registry::report().map_or(0, |r| {
            r.dangling
                .iter()
                .filter(|d| d.kind != RefKind::Startup)
                .count()
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_found_means_no_issues() {
        assert!(describe(Findings::default()).is_empty());
    }

    #[test]
    fn each_kind_of_problem_is_described_once() {
        let issues = describe(Findings {
            dead_startup: vec!["Agent".into()],
            leftovers: vec!["Agent".into(), "Other".into()],
            several_versions: vec![vec!["Tool 2.0".into(), "Tool 1.0".into()]],
            broken_shortcuts: 3,
            stale_registry: 40,
        });
        let titles: Vec<&str> = issues.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "1 startup entry points to a program that is gone",
                "2 uninstalled programs left folders behind",
                "1 program is installed in more than one version",
                "3 shortcuts are broken",
                "40 registry entries point to things that are gone",
            ]
        );
        assert_eq!(issues[2].details, ["Tool 2.0, Tool 1.0"]);
        let minor: Vec<bool> = issues.iter().map(|i| i.minor).collect();
        assert_eq!(minor, [false, false, false, false, true]);
    }
}
