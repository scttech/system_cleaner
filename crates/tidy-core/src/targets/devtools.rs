//! Developer-tool caches. Per-OS *locations* come from `platform/` as a [`DevLayout`];
//! what each cache is, how risky it is, and what it costs to rebuild lives here once.
//!
//! These are `Review` targets: deleting them is safe, but rebuilding them takes time (and
//! often network), so they are never pre-selected. The default minimum age protects
//! caches in active use.

use std::fs;
use std::path::{Path, PathBuf};

use super::{Target, DAY};
use crate::plan::{DeleteMode, RebuildCost, Risk};

/// Where each tool keeps its cache on this OS. Empty vectors are fine.
#[derive(Debug, Default)]
pub(crate) struct DevLayout {
    pub npm: Vec<PathBuf>,
    pub yarn: Vec<PathBuf>,
    pub pip: Vec<PathBuf>,
    pub cargo: Vec<PathBuf>,
    pub gradle: Vec<PathBuf>,
    pub go_build: Vec<PathBuf>,
    pub nuget_http: Vec<PathBuf>,
    pub jetbrains: Vec<PathBuf>,
    pub playwright: Vec<PathBuf>,
    pub puppeteer: Vec<PathBuf>,
    pub maven: Vec<PathBuf>,
    pub pnpm: Vec<PathBuf>,
}

/// Cargo's download caches under `~/.cargo` (the compiled output of your projects is not
/// here, and neither are installed binaries or credentials).
pub(crate) fn cargo_dirs(home: &Path) -> Vec<PathBuf> {
    ["registry/cache", "registry/src", "git/checkouts"]
        .iter()
        .map(|d| home.join(".cargo").join(d))
        .collect()
}

/// `<base>/<product>/{caches,index}` for each JetBrains product directory that has them.
pub(crate) fn jetbrains_roots(base: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(base) else {
        return Vec::new();
    };
    let mut roots: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .flat_map(|e| ["caches", "index"].map(|d| e.path().join(d)))
        .filter(|p| p.is_dir())
        .collect();
    roots.sort();
    roots
}

/// Targets that are *not* simply regenerable move to the Trash instead of being deleted
/// permanently, so the user can still get them back.
fn dev_trash(id: &str, label: &str, description: &str, roots: Vec<PathBuf>) -> Target {
    let mut t = dev(id, label, description, roots);
    t.mode = DeleteMode::Trash;
    t
}

fn dev(id: &str, label: &str, description: &str, roots: Vec<PathBuf>) -> Target {
    Target::new(
        format!("dev.{id}"),
        label,
        description,
        Risk::Review,
        DeleteMode::PermanentCache,
    )
    .with_roots(roots)
    .with_min_age(7 * DAY)
}

pub(crate) fn dev_targets(l: DevLayout) -> Vec<Target> {
    use RebuildCost::{High, Low, Moderate};
    vec![
        dev(
            "npm",
            "npm cache",
            "Packages npm has downloaded before.",
            l.npm,
        )
        .with_impact(
            Moderate,
            "npm downloads packages again the next time you install them, so the first installs afterwards are slower and need an internet connection. Installs that rely on the offline cache will fail.",
        ),
        dev(
            "yarn",
            "Yarn cache",
            "Packages Yarn has downloaded before.",
            l.yarn,
        )
        .with_impact(
            Moderate,
            "Yarn downloads packages again the next time you install them, so the first installs afterwards are slower and need an internet connection.",
        ),
        dev(
            "pip",
            "pip cache",
            "Python packages (and wheels built from source) pip has downloaded before.",
            l.pip,
        )
        .with_impact(
            Moderate,
            "pip downloads packages again on the next install, and rebuilds any that were compiled from source, which can take minutes for large packages. Needs an internet connection.",
        ),
        dev(
            "cargo",
            "Cargo registry and git caches",
            "Downloaded crate files and git checkouts in ~/.cargo. Your projects' build output is not touched.",
            l.cargo,
        )
        .with_impact(
            Moderate,
            "Cargo downloads the crates your projects need again on the next build, so the first build afterwards is slower and needs an internet connection. Offline builds will fail until they are fetched.",
        ),
        dev(
            "gradle",
            "Gradle caches",
            "Downloaded dependencies, plugins and build caches in ~/.gradle.",
            l.gradle,
        )
        .with_impact(
            High,
            "Gradle downloads every dependency and plugin again and the next build of each project is a full build. This can take many minutes per project, and offline builds will fail.",
        ),
        dev(
            "go-build",
            "Go build cache",
            "Compiled Go packages.",
            l.go_build,
        )
        .with_impact(
            Moderate,
            "Go recompiles packages on the next build, so the first build of each project afterwards is much slower.",
        ),
        dev(
            "nuget-http",
            "NuGet download cache",
            "Cached NuGet package metadata and downloads.",
            l.nuget_http,
        )
        .with_impact(
            Low,
            "NuGet fetches package information again when it needs it. Restores are slightly slower at first.",
        ),
        dev(
            "jetbrains",
            "JetBrains IDE caches and indexes",
            "Project indexes and caches kept by IntelliJ, PyCharm, Rider and other JetBrains IDEs.",
            l.jetbrains,
        )
        .with_impact(
            Moderate,
            "The IDE re-indexes each project the next time you open it. Large projects can take several minutes before search, navigation and inspections work normally again. Close the IDE first.",
        ),
        dev(
            "playwright",
            "Playwright browsers",
            "Browser builds downloaded for Playwright tests.",
            l.playwright,
        )
        .with_impact(
            High,
            "Each browser is a download of hundreds of megabytes. Playwright tests fail until you run `npx playwright install` again.",
        ),
        dev(
            "puppeteer",
            "Puppeteer browsers",
            "Browser builds downloaded for Puppeteer.",
            l.puppeteer,
        )
        .with_impact(
            High,
            "Each browser is a download of hundreds of megabytes. Puppeteer scripts fail until the browser is downloaded again (usually on the next package install).",
        ),
        dev_trash(
            "maven",
            "Maven local repository",
            "Everything in ~/.m2/repository: downloaded dependencies AND anything you installed locally with `mvn install`.",
            l.maven,
        )
        .with_impact(
            High,
            "Maven downloads every dependency again on the next build, which can take a long time and needs an internet connection. Offline builds fail until then.",
        )
        .with_warning(
            "This is not only a cache. `mvn install` puts your own projects' builds here, and it may hold private or internal artifacts and old versions that are no longer published anywhere, so they could be impossible to get back. Tidy moves it to the Trash rather than deleting it, but check that nothing you need only exists here before emptying the Trash.",
        ),
        dev_trash(
            "pnpm",
            "pnpm store",
            "pnpm's shared package store.",
            l.pnpm,
        )
        .with_impact(
            Moderate,
            "pnpm downloads packages again on the next install, so the first installs afterwards are slower and need an internet connection.",
        )
        .with_warning(
            "pnpm hard-links these files into your projects' node_modules, so the space freed can be much LESS than the size shown (files still linked from a project stay on disk). Existing projects keep working, but they stop sharing disk space with the store until reinstalled. `pnpm store prune` is pnpm's own way to remove only unused packages and is usually the better choice.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::RebuildCost;
    use crate::testutil::write_file;

    fn layout_with_one_root_each() -> DevLayout {
        let r = |n: &str| vec![PathBuf::from("/x").join(n)];
        DevLayout {
            npm: r("npm"),
            yarn: r("yarn"),
            pip: r("pip"),
            cargo: r("cargo"),
            gradle: r("gradle"),
            go_build: r("go"),
            nuget_http: r("nuget"),
            jetbrains: r("jb"),
            playwright: r("pw"),
            puppeteer: r("pp"),
            maven: r("mvn"),
            pnpm: r("pnpm"),
        }
    }

    #[test]
    fn every_dev_target_is_review_pure_cache_aged_and_explained() {
        let targets = dev_targets(layout_with_one_root_each());
        assert_eq!(targets.len(), 12);
        for t in &targets {
            assert!(t.id.starts_with("dev."), "{}", t.id);
            assert_eq!(t.risk, Risk::Review, "{} must never be pre-selected", t.id);
            // Not-simply-regenerable stores go to the Trash and carry a warning; the rest
            // are pure caches.
            let needs_care = t.id == "dev.maven" || t.id == "dev.pnpm";
            if needs_care {
                assert_eq!(t.mode, DeleteMode::Trash, "{} must be reversible", t.id);
                let w = t.impact.as_ref().and_then(|i| i.warning.as_ref());
                assert!(
                    w.is_some_and(|w| w.len() > 80),
                    "{} needs a real warning",
                    t.id
                );
            } else {
                assert_eq!(t.mode, DeleteMode::PermanentCache, "{}", t.id);
                assert!(t.impact.as_ref().unwrap().warning.is_none(), "{}", t.id);
            }
            assert_eq!(t.min_age, Some(7 * DAY), "{}", t.id);
            assert_eq!(t.roots.len(), 1, "{}", t.id);
            let impact = t
                .impact
                .as_ref()
                .unwrap_or_else(|| panic!("{} has no impact", t.id));
            assert!(impact.note.len() > 30, "{} note too thin", t.id);
        }
    }

    #[test]
    fn expensive_rebuilds_are_labelled_as_such() {
        let targets = dev_targets(layout_with_one_root_each());
        let cost = |id: &str| {
            targets
                .iter()
                .find(|t| t.id == id)
                .unwrap()
                .impact
                .as_ref()
                .unwrap()
                .rebuild
        };
        assert_eq!(cost("dev.gradle"), RebuildCost::High);
        assert_eq!(cost("dev.playwright"), RebuildCost::High);
        assert_eq!(cost("dev.npm"), RebuildCost::Moderate);
        assert_eq!(cost("dev.nuget-http"), RebuildCost::Low);
    }

    #[test]
    fn maven_warns_that_installed_artifacts_may_be_unrecoverable() {
        let targets = dev_targets(layout_with_one_root_each());
        let maven = targets.iter().find(|t| t.id == "dev.maven").unwrap();
        let w = maven.impact.as_ref().unwrap().warning.as_ref().unwrap();
        assert!(w.contains("mvn install") && w.contains("impossible to get back"));
        assert!(w.contains("Trash"));
        assert_eq!(maven.impact.as_ref().unwrap().rebuild, RebuildCost::High);
    }

    #[test]
    fn pnpm_warns_that_reported_space_overstates_what_is_freed() {
        let targets = dev_targets(layout_with_one_root_each());
        let pnpm = targets.iter().find(|t| t.id == "dev.pnpm").unwrap();
        let w = pnpm.impact.as_ref().unwrap().warning.as_ref().unwrap();
        assert!(w.contains("hard-links") && w.contains("LESS"));
        assert!(w.contains("pnpm store prune"));
    }

    #[test]
    fn dev_notes_mention_the_consequence_for_the_user() {
        let targets = dev_targets(layout_with_one_root_each());
        let npm = targets.iter().find(|t| t.id == "dev.npm").unwrap();
        let note = &npm.impact.as_ref().unwrap().note;
        assert!(note.contains("download") && note.contains("internet"));
    }

    #[test]
    fn jetbrains_roots_find_caches_and_index_per_product() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("Rider2024.1/caches/a"), 1);
        write_file(&t.path().join("Rider2024.1/index/b"), 1);
        write_file(&t.path().join("Rider2024.1/log/c"), 1);
        write_file(&t.path().join("PyCharm2023.3/caches/d"), 1);
        write_file(&t.path().join("Toolbox/state.json"), 1);
        let roots = jetbrains_roots(t.path());
        let names: Vec<_> = roots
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
                "PyCharm2023.3/caches",
                "Rider2024.1/caches",
                "Rider2024.1/index"
            ]
        );
        assert!(jetbrains_roots(&t.path().join("missing")).is_empty());
    }
}
