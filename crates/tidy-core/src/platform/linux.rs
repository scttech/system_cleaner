use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::inuse::InUse;

use crate::plan::{DeleteMode, Risk};
use crate::schedule::{Frequency, SCAN_ARG};
use crate::system_clean::{Exit, Task};
use crate::targets::devtools::{cargo_dirs, dev_targets, jetbrains_roots, DevLayout};
use crate::targets::{browser_cache_target, chromium_roots, firefox_roots, Locations, Target, DAY};

pub(crate) use super::unix::{
    crosses_mount, is_link, is_lock_error, os_str_to_units, remove_file, units_to_os_string,
    OwnerCheck,
};

pub(crate) fn normalize_separators(p: PathBuf) -> PathBuf {
    p
}

pub(crate) fn compare_key(p: &Path) -> PathBuf {
    p.to_path_buf()
}

pub(crate) fn system_protected_trees() -> Vec<PathBuf> {
    [
        "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/usr", "/etc", "/boot", "/dev", "/proc",
        "/sys", "/run", "/var", "/opt", "/srv", "/root", "/snap",
    ]
    .iter()
    .map(PathBuf::from)
    .collect()
}

pub(crate) fn system_protected_exact() -> Vec<PathBuf> {
    vec![PathBuf::from("/home")]
}

pub(crate) fn home_protected_subdirs() -> &'static [&'static str] {
    &[".ssh", ".gnupg", ".aws"]
}

const UNIT: &str = "tidy-scan";

fn unit_dir() -> std::io::Result<PathBuf> {
    dirs::config_dir()
        .map(|c| c.join("systemd/user"))
        .ok_or_else(|| std::io::Error::other("could not locate your config folder"))
}

fn service_unit(program: &Path) -> String {
    // `%` is special in unit files; quotes keep spaces together.
    let exe = program
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("[Unit]\nDescription=Tidy scheduled scan\n\n[Service]\nType=oneshot\nExecStart=\"{exe}\" {SCAN_ARG}\n")
}

fn timer_unit(every: Frequency, hour: u8) -> String {
    let day = match every {
        Frequency::Weekly => "Mon *-*-*",
        Frequency::Monthly => "*-*-01",
        Frequency::Daily | Frequency::Off => "*-*-*",
    };
    format!("[Unit]\nDescription=Tidy scheduled scan\n\n[Timer]\nOnCalendar={day} {hour:02}:00:00\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n")
}

fn systemctl(args: &[&str]) -> std::io::Result<()> {
    let out = std::process::Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "systemctl failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

pub(crate) fn install_schedule(program: &Path, every: Frequency, hour: u8) -> std::io::Result<()> {
    let dir = unit_dir()?;
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(format!("{UNIT}.service")), service_unit(program))?;
    std::fs::write(dir.join(format!("{UNIT}.timer")), timer_unit(every, hour))?;
    let timer = format!("{UNIT}.timer");
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", &timer])?;
    systemctl(&["restart", &timer])
}

/// Stops and disables the timer. Its files are left where they are.
pub(crate) fn remove_schedule() -> std::io::Result<()> {
    if !unit_dir()?.join(format!("{UNIT}.timer")).exists() {
        return Ok(());
    }
    systemctl(&["disable", "--now", &format!("{UNIT}.timer")])
}

/// Tools at fixed system paths, never found through `PATH`.
pub(crate) fn system_tasks() -> Vec<Task> {
    if !Path::new(PKEXEC).is_file() {
        return Vec::new();
    }
    let task = |id, name, description, warning, program: &str, args: &[&str]| Task {
        id,
        name,
        description,
        warning,
        interactive: false,
        program: PathBuf::from(program),
        args: args.iter().map(|a| a.to_string()).collect(),
    };
    let tasks = vec![
        task(
            "apt-cache",
            "Downloaded packages (APT)",
            "Removes the package files APT keeps after installing them.",
            "Reinstalling a package downloads it again.",
            "/usr/bin/apt-get",
            &["clean"],
        ),
        task(
            "dnf-cache",
            "Downloaded packages (DNF)",
            "Removes the package files DNF keeps after installing them.",
            "Reinstalling a package downloads it again.",
            "/usr/bin/dnf",
            &["clean", "packages"],
        ),
        task(
            "journal",
            "Old system logs",
            "Removes system log entries older than four weeks.",
            "Older logs are gone, so you cannot use them to look into past problems.",
            "/usr/bin/journalctl",
            &["--vacuum-time=4weeks"],
        ),
    ];
    tasks.into_iter().filter(|t| t.program.is_file()).collect()
}

const PKEXEC: &str = "/usr/bin/pkexec";

pub(crate) fn run_elevated(program: &Path, args: &[String]) -> std::io::Result<Exit> {
    let status = std::process::Command::new(PKEXEC)
        .arg(program)
        .args(args)
        .status()?;
    match status.code() {
        // pkexec: 126 is a dismissed prompt, 127 is not authorized.
        Some(126 | 127) => Ok(Exit::Declined),
        Some(code) => Ok(Exit::Code(code)),
        None => Err(std::io::Error::other("the tool ended unexpectedly")),
    }
}

pub(crate) fn targets(loc: &Locations) -> Vec<Target> {
    let cache = &loc.cache;
    let chrome = cache.join("google-chrome");
    let chromium = cache.join("chromium");
    let brave = cache.join("BraveSoftware/Brave-Browser");
    let firefox = cache.join("mozilla/firefox");
    let chrome_dirs = ["Cache", "Code Cache", "GPUCache"];
    let trash = loc.home.join(".local/share/Trash");

    let mut t = vec![
        Target::new(
            "linux.cache",
            "User cache",
            "Application caches in ~/.cache untouched for a week. Apps rebuild what they need.",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_roots([cache.clone()])
        .with_excludes([
            cache.join("google-chrome"),
            cache.join("chromium"),
            cache.join("BraveSoftware"),
            cache.join("mozilla"),
            cache.join("pip"),
            cache.join("yarn"),
            cache.join("go-build"),
            cache.join("JetBrains"),
            cache.join("ms-playwright"),
            cache.join("puppeteer"),
        ])
        .with_min_age(7 * DAY),
        browser_cache_target(
            "linux.browser.chrome",
            "Chrome",
            chromium_roots(&chrome, &chrome_dirs),
        ),
        browser_cache_target(
            "linux.browser.chromium",
            "Chromium",
            chromium_roots(&chromium, &chrome_dirs),
        ),
        browser_cache_target(
            "linux.browser.brave",
            "Brave",
            chromium_roots(&brave, &chrome_dirs),
        ),
        browser_cache_target(
            "linux.browser.firefox",
            "Firefox",
            firefox_roots(&firefox, "cache2"),
        ),
        Target::new(
            "linux.tmp",
            "Temporary files",
            "Files you own in the temp directory that have not been touched for a week.",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_roots([loc.temp.clone()])
        .with_min_age(7 * DAY)
        .owner_only(),
        Target::new(
            "linux.trash",
            "Trash",
            "Items you already deleted. Emptying the trash frees the space permanently.",
            Risk::Review,
            DeleteMode::PermanentCache,
        )
        .with_roots([trash.join("files"), trash.join("info")]),
    ];
    t.extend(dev_targets(DevLayout {
        npm: vec![loc.home.join(".npm/_cacache")],
        yarn: vec![cache.join("yarn")],
        pip: vec![cache.join("pip")],
        cargo: cargo_dirs(&loc.home),
        gradle: vec![loc.home.join(".gradle/caches")],
        go_build: vec![cache.join("go-build")],
        nuget_http: vec![loc.home.join(".local/share/NuGet/v3-cache")],
        jetbrains: jetbrains_roots(&cache.join("JetBrains")),
        playwright: vec![cache.join("ms-playwright")],
        puppeteer: vec![cache.join("puppeteer")],
        maven: vec![loc.home.join(".m2/repository")],
        pnpm: vec![loc.home.join(".local/share/pnpm/store")],
    }));
    t
}

/// A snapshot of the files held open by processes we are allowed to inspect.
pub(crate) struct InUseImpl {
    open: HashSet<PathBuf>,
    available: bool,
}

impl InUseImpl {
    pub(crate) fn new() -> Self {
        let mut open = HashSet::new();
        let available = fs::read_dir("/proc/self/fd").is_ok();
        if let Ok(procs) = fs::read_dir("/proc") {
            for p in procs.filter_map(Result::ok) {
                let is_pid = p
                    .file_name()
                    .to_string_lossy()
                    .bytes()
                    .all(|b| b.is_ascii_digit());
                if !is_pid {
                    continue;
                }
                let Ok(fds) = fs::read_dir(p.path().join("fd")) else {
                    continue; // another user's process, or it exited
                };
                for fd in fds.filter_map(Result::ok) {
                    if let Ok(target) = fs::read_link(fd.path()) {
                        open.insert(target);
                    }
                }
            }
        }
        Self { open, available }
    }

    pub(crate) fn check(&self, path: &Path) -> InUse {
        if !self.available {
            return InUse::Unknown;
        }
        match fs::canonicalize(path) {
            Ok(real) if self.open.contains(&real) => InUse::Yes,
            Ok(_) => InUse::No,
            Err(_) => InUse::Unknown,
        }
    }
}
