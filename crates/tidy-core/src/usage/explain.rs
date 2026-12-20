//! Plain-language notes on what the big things in a measured tree are. Read-only: it only
//! looks at names and sizes already measured.

use std::borrow::Cow;
use std::path::Path;

use serde::Serialize;

use super::{Kind, Usage};

/// Smaller things than this are not worth explaining.
const MIN_BYTES: u64 = 500 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub id: usize,
    pub path: String,
    pub bytes: u64,
    pub title: String,
    /// What it is, and what can safely be done about it.
    pub advice: &'static str,
    /// The screen where this can be dealt with, if there is one.
    pub link: Option<Link>,
    /// Commands the person can run themselves. Tidy never runs them.
    pub commands: Vec<Command>,
    /// The biggest things directly inside, largest first.
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// Tidy's System cleanup screen.
    SystemCleanup,
    /// The installed apps page of Windows Settings.
    InstalledApps,
}

fn link_for(title: &str) -> Option<Link> {
    match title {
        "Windows itself" => Some(Link::SystemCleanup),
        "Installed programs"
        | "Installed programs (32-bit)"
        | "Data shared by programs"
        | "Roblox" => Some(Link::InstalledApps),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Command {
    pub run: Cow<'static, str>,
    pub does: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub name: String,
    pub bytes: u64,
}

const fn cmd(run: &'static str, does: &'static str) -> Command {
    Command {
        run: Cow::Borrowed(run),
        does,
    }
}

/// Commands for the rules that have them, by title. Fixed text, except the one line made by
/// [`compact_steps`].
const COMMANDS: &[(&str, &[Command])] = &[
    ("Docker's data", &[
        cmd("docker system df", "Shows what is using the space. Changes nothing."),
        cmd("docker builder prune", "Removes the build cache."),
        cmd("docker system prune", "Removes stopped containers, unused networks, untagged images and build cache. Volumes are kept."),
    ]),
    ("Hibernation file", &[
        cmd("powercfg /h off", "Run in an administrator terminal. Turns off Hibernate and Fast Startup."),
    ]),
    ("npm download cache", &[
        cmd("npm cache clean --force", "Clears the _cacache folder. It does not clear _npx."),
    ]),
    ("Python (pip) download cache", &[cmd("pip cache purge", "Clears the whole cache.")]),
    ("Playwright test browsers", &[
        cmd("npx playwright uninstall --all", "Removes the browsers of every Playwright install."),
    ]),
    ("Rust toolchains", &[cmd("rustup toolchain list", "Shows the installed toolchains. Changes nothing.")]),
];

/// How the measurement compares with the drive. Only given when a whole drive was measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Drive {
    pub total: u64,
    pub free: u64,
    pub used: u64,
    /// Used space the measurement could not see.
    pub unseen: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Explanation {
    pub drive: Option<Drive>,
    /// Largest first.
    pub findings: Vec<Finding>,
}

/// `(folders, title, advice)`. The names must be the last parts of the path, lowercase. A
/// leading `^` means they must be the whole path below the drive.
type Rule = (&'static [&'static str], &'static str, &'static str);

const RULES: &[Rule] = &[
    (&["appdata", "local", "docker"], "Docker's data", "Images, containers and volumes. Look before you prune, and do not delete the file yourself."),
    (&["^hiberfil.sys"], "Hibernation file", "Used by Hibernate and Fast Startup. Remove it only if you never hibernate."),
    (&["^pagefile.sys"], "Page file", "Extra memory that Windows manages. Leave it alone."),
    (&["^windows"], "Windows itself", "Do not delete anything here. Old update files can be removed on the System cleanup screen."),
    (&["^program files"], "Installed programs", "Uninstall programs you no longer use in Windows Settings."),
    (&["^program files (x86)"], "Installed programs (32-bit)", "Uninstall programs you no longer use in Windows Settings."),
    (&["^programdata"], "Data shared by programs", "Kept by programs for all accounts. Uninstalling a program is the safe way to remove its share."),
    (&["^$recycle.bin"], "Recycle Bin", "Empty the Recycle Bin to get this back."),
    (&["appdata", "local", "npm-cache"], "npm download cache", "Packages are downloaded again when needed."),
    (&["appdata", "local", "pip"], "Python (pip) download cache", "Packages are downloaded again when needed."),
    (&["appdata", "local", "ms-playwright"], "Playwright test browsers", "Downloaded again when a project needs them."),
    (&["appdata", "local", "jetbrains"], "JetBrains IDE caches and versions", "Often includes versions you no longer use. Remove old ones in JetBrains Toolbox."),
    (&["appdata", "roaming", "jetbrains"], "JetBrains settings and plugins", "Folders for old IDE versions can usually go once you no longer use that version."),
    (&["appdata", "roaming", "adobe"], "Adobe data and media cache", "The media cache can be cleared from the Adobe app's preferences."),
    (&["appdata", "local", "roblox"], "Roblox", "Uninstalling Roblox frees this."),
    (&["appdata", "local", "google"], "Google apps, mostly Chrome", "Holds your browser profile. Tidy's scan clears the cache part safely."),
    (&["appdata", "local", "microsoft"], "Microsoft apps (Edge, Outlook, Office)", "Mostly app data and caches. Tidy's scan clears the safe parts; leave the rest."),
    (&["appdata", "roaming", "code"], "Visual Studio Code data", "Settings, history and caches for VS Code."),
    (&[".vscode"], "Visual Studio Code extensions", "Uninstall extensions you no longer use."),
    (&[".rustup"], "Rust toolchains", "Keep the ones your projects use."),
    (&[".cargo"], "Rust package cache", "Downloaded again when needed."),
    (&[".gradle"], "Gradle cache", "Downloaded again when needed."),
    (&[".m2"], "Maven package cache", "Downloaded again when needed."),
];

fn matches(parts: &[String], pattern: &[&str]) -> bool {
    match pattern.first() {
        Some(first) if first.starts_with('^') => {
            parts.len() == pattern.len()
                && parts[0] == first[1..]
                && parts[1..].iter().zip(&pattern[1..]).all(|(a, b)| a == b)
        }
        _ => {
            parts.len() >= pattern.len()
                && parts[parts.len() - pattern.len()..]
                    .iter()
                    .zip(pattern)
                    .all(|(a, b)| a == b)
        }
    }
}

/// What to say about the item at `parts` (lowercase names below the drive), if anything.
fn describe(parts: &[String], me: &str) -> Option<(String, &'static str)> {
    if let [users, name] = parts {
        if users == "users" && !me.is_empty() {
            let shared = ["public", "default", "all users", "default user"];
            if name != &me.to_lowercase() && !shared.contains(&name.as_str()) {
                return Some((
                    format!("Another account: {name}"),
                    "Files belonging to another user of this PC. Ask them before removing anything.",
                ));
            }
        }
    }
    RULES
        .iter()
        .find(|(pattern, ..)| matches(parts, pattern))
        .map(|(_, title, advice)| (title.to_string(), *advice))
}

/// Shrinking Docker's disk file, which does not get smaller when things are deleted inside
/// it. Only offered when that file is there. The one path put into a command is this one; a
/// Windows path cannot hold a quote or a line break, so it cannot end the quoted text.
fn compact_steps(docker: &Path) -> Vec<Command> {
    let disk = docker.join("wsl").join("disk").join("docker_data.vhdx");
    if !disk.is_file() {
        return Vec::new();
    }
    vec![
        cmd("wsl -d docker-desktop fstrim -av", "To shrink the disk file, after removing things: with Docker Desktop running, this releases the freed space inside it. If it fails, carry on."),
        cmd("wsl --shutdown", "Next, quit Docker Desktop from its tray icon, then run this. It stops every WSL distribution."),
        cmd("diskpart", "Next, run this in an administrator terminal, then enter the following lines one at a time."),
        Command {
            run: format!("select vdisk file=\"{}\"", disk.display()).into(),
            does: "In diskpart.",
        },
        cmd("attach vdisk readonly", "In diskpart."),
        cmd("compact vdisk", "In diskpart. Can take several minutes; do not interrupt it."),
        cmd("detach vdisk", "In diskpart."),
        cmd("exit", "Leaves diskpart. Start Docker Desktop again afterwards."),
    ]
}

fn commands_for(title: &str, path: &Path) -> Vec<Command> {
    let mut commands = COMMANDS
        .iter()
        .find(|(t, _)| *t == title)
        .map_or_else(Vec::new, |(_, c)| c.to_vec());
    if title == "Docker's data" {
        commands.extend(compact_steps(path));
    }
    commands
}

impl Usage {
    /// Up to six things inside `id` of at least `min` bytes. A folder holding only one such
    /// thing is looked through, so the answer is not just a wrapper folder's name.
    fn parts(&self, id: usize, min: u64) -> Vec<Part> {
        let big = |of: usize| {
            self.nodes[of]
                .children
                .iter()
                .copied()
                .filter(|&c| self.nodes[c].bytes >= min && self.nodes[c].kind != Kind::SmallFiles)
                .collect::<Vec<_>>()
        };
        let name = |of: usize| self.nodes[of].name.to_string_lossy().into_owned();
        let mut found = big(id);
        let mut prefix = String::new();
        while let [only] = found[..] {
            let deeper = big(only);
            if deeper.is_empty() {
                break;
            }
            prefix = format!("{prefix}{}{}", name(only), std::path::MAIN_SEPARATOR);
            found = deeper;
        }
        found
            .into_iter()
            .take(6)
            .map(|c| Part {
                name: format!("{prefix}{}", name(c)),
                bytes: self.nodes[c].bytes,
            })
            .collect()
    }

    /// Names the big things in the tree. `me` is the current user's account name.
    pub fn explain(&self, me: &str) -> Explanation {
        let drive = self.root.parent().is_none().then(|| {
            crate::platform::drive_space(&self.root).map(|(total, free)| {
                let used = total.saturating_sub(free);
                Drive {
                    total,
                    free,
                    used,
                    unseen: used.saturating_sub(self.total_bytes()),
                }
            })
        });
        Explanation {
            drive: drive.flatten(),
            findings: self.findings(me, MIN_BYTES),
        }
    }

    fn findings(&self, me: &str, min: u64) -> Vec<Finding> {
        let mut out = Vec::new();
        let mut todo = vec![0];
        while let Some(id) = todo.pop() {
            let node = &self.nodes[id];
            // Nothing inside something small can be big.
            if node.bytes < min || node.kind == Kind::SmallFiles {
                continue;
            }
            let path = self.path_of(id);
            let parts: Vec<String> = path
                .components()
                .filter_map(|c| match c {
                    std::path::Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()),
                    _ => None,
                })
                .collect();
            match describe(&parts, me) {
                // What is inside is covered by this note, so it is not listed again.
                Some((title, advice)) => out.push(Finding {
                    id,
                    path: path.display().to_string(),
                    bytes: node.bytes,
                    link: link_for(&title),
                    commands: commands_for(&title, &path),
                    parts: self.parts(id, min / 5),
                    title,
                    advice,
                }),
                None => todo.extend(&node.children),
            }
        }
        out.sort_by_key(|f| std::cmp::Reverse(f.bytes));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{CancelToken, NullSink};
    use crate::testutil::write_file;

    fn parts(p: &str) -> Vec<String> {
        p.split('/').map(str::to_string).collect()
    }

    fn title(p: &str) -> Option<String> {
        describe(&parts(p), "Me").map(|(t, _)| t)
    }

    #[test]
    fn every_command_list_belongs_to_a_rule() {
        for (title, _) in COMMANDS {
            assert!(RULES.iter().any(|(_, t, _)| t == title), "{title}");
        }
    }

    #[test]
    fn links_go_with_the_right_rules() {
        let link = |p: &str| link_for(&title(p).unwrap());
        assert_eq!(link("windows"), Some(Link::SystemCleanup));
        for p in [
            "program files",
            "program files (x86)",
            "programdata",
            "appdata/local/roblox",
        ] {
            assert_eq!(link(p), Some(Link::InstalledApps), "{p}");
        }
        assert_eq!(link(".m2"), None);
    }

    #[test]
    fn compacting_steps_appear_only_when_the_disk_file_is_there() {
        let t = tempfile::tempdir().unwrap();
        let docker = t.path().join("Docker");
        let without = commands_for("Docker's data", &docker);
        assert!(!without.iter().any(|c| c.run == "compact vdisk"));

        write_file(&docker.join("wsl/disk/docker_data.vhdx"), 1);
        let with = commands_for("Docker's data", &docker);
        assert_eq!(with.len(), without.len() + 8);
        assert!(with
            .iter()
            .any(|c| c.run.starts_with("select vdisk file=\"")
                && c.run.ends_with("docker_data.vhdx\"")));
    }

    #[test]
    fn anchored_names_only_match_directly_under_the_drive() {
        assert_eq!(title("windows").unwrap(), "Windows itself");
        assert_eq!(title("users/me/projects/windows"), None);
    }

    #[test]
    fn other_accounts_are_named_but_not_yours_or_shared_ones() {
        assert_eq!(title("users/sam").unwrap(), "Another account: sam");
        assert_eq!(title("users/me"), None);
        assert_eq!(title("users/public"), None);
    }

    #[test]
    fn a_known_folder_is_listed_once_with_its_whole_size() {
        let t = tempfile::tempdir().unwrap();
        write_file(&t.path().join("AppData/Local/pip/a/one"), 300);
        write_file(&t.path().join("AppData/Local/pip/two"), 200);
        write_file(&t.path().join("AppData/Local/other/three"), 900);
        let u = super::super::analyze(t.path(), &NullSink, &CancelToken::new()).unwrap();
        let found = u.findings("me", 100);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].bytes, 500);
        assert_eq!(found[0].title, "Python (pip) download cache");
        let inside: Vec<_> = found[0]
            .parts
            .iter()
            .map(|p| (p.name.as_str(), p.bytes))
            .collect();
        assert_eq!(inside, [("a", 300), ("two", 200)]);
        assert_eq!(found[0].commands[0].run, "pip cache purge");
        assert!(u.findings("me", 1000).is_empty());
        assert!(u.explain("me").drive.is_none(), "not a whole drive");
    }
}
