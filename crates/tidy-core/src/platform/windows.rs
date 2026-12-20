use std::ffi::{OsStr, OsString};
use std::fs::{Metadata, OpenOptions};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::inuse::InUse;
use crate::plan::{DeleteMode, Risk};
use crate::schedule::{Frequency, SCAN_ARG};
use crate::system_clean::{Exit, Task};
use crate::targets::devtools::{cargo_dirs, dev_targets, jetbrains_roots, DevLayout};
use crate::targets::{
    browser_cache_target, chromium_roots, firefox_roots, Filter, Locations, Target, DAY,
};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Strips `\\?\` / `\\?\UNC\` prefixes (added by `canonicalize`), treats `/` like `\`,
/// and lowercases.
pub(crate) fn compare_key(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let s = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    };
    PathBuf::from(s.replace('/', "\\").to_lowercase())
}

/// Rewrites `/` as `\` so paths built from "a/b" strings display and compare consistently.
/// Verbatim (`\\?\`) paths are left alone: there `/` is a legal file-name character.
pub(crate) fn normalize_separators(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if s.starts_with(r"\\?\") || !s.contains('/') {
        return p;
    }
    PathBuf::from(s.replace('/', "\\"))
}

/// Symlinks, junctions, and other reparse points (this also covers cloud-file
/// placeholders such as OneDrive, which are deliberately left alone).
pub(crate) fn is_link(md: &Metadata) -> bool {
    md.file_type().is_symlink() || md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Volume mount points are reparse points, so `is_link` already refuses them.
pub(crate) fn crosses_mount(_path: &Path) -> bool {
    false
}

fn env_or(name: &str, default: &str) -> PathBuf {
    let v: OsString = std::env::var_os(name).unwrap_or_else(|| default.into());
    PathBuf::from(v)
}

pub(crate) fn system_protected_trees() -> Vec<PathBuf> {
    let drive = env_or("SystemDrive", "C:");
    let mut v = vec![
        env_or("SystemRoot", r"C:\Windows"),
        env_or("ProgramFiles", r"C:\Program Files"),
        env_or("ProgramFiles(x86)", r"C:\Program Files (x86)"),
        env_or("ProgramW6432", r"C:\Program Files"),
        env_or("ProgramData", r"C:\ProgramData"),
    ];
    for name in ["Recovery", "System Volume Information"] {
        let mut p = drive.clone().into_os_string();
        p.push("\\");
        v.push(PathBuf::from(p).join(name));
    }
    v
}

pub(crate) fn system_protected_exact() -> Vec<PathBuf> {
    Vec::new()
}

pub(crate) fn home_protected_subdirs() -> &'static [&'static str] {
    &[".ssh", ".gnupg", ".aws"]
}

const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

pub(crate) fn remove_file(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut perms = std::fs::metadata(path)?.permissions();
            if !perms.readonly() {
                return Err(e);
            }
            // Windows only: here "readonly" is just the read-only attribute. The Unix
            // concern behind this lint (making a file world-writable) does not apply.
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            std::fs::set_permissions(path, perms)?;
            std::fs::remove_file(path)
        }
        other => other,
    }
}

/// Sharing and lock violations: another process has the file open.
pub(crate) fn is_lock_error(e: &std::io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

pub(crate) fn os_str_to_units(s: &OsStr) -> Vec<u32> {
    s.encode_wide().map(u32::from).collect()
}

pub(crate) fn units_to_os_string(units: &[u32]) -> Option<OsString> {
    let wide: Option<Vec<u16>> = units.iter().map(|&u| u16::try_from(u).ok()).collect();
    wide.map(|w| OsString::from_wide(&w))
}

/// Exclusive-share probe: opening with share mode 0 fails with a sharing violation if any
/// other handle to the file is open.
pub(crate) struct InUseImpl;

impl InUseImpl {
    pub(crate) fn new() -> Self {
        Self
    }

    pub(crate) fn check(&self, path: &Path) -> InUse {
        match OpenOptions::new().read(true).share_mode(0).open(path) {
            Ok(_) => InUse::No,
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => InUse::Yes,
            Err(_) => InUse::Unknown,
        }
    }
}

/// Per-user locations on Windows are already private to the user.
pub(crate) struct OwnerCheck;

impl OwnerCheck {
    pub(crate) fn detect() -> Self {
        Self
    }

    pub(crate) fn is_owner(&self, _md: &Metadata) -> bool {
        true
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root_path_name: *const u16) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(callback: extern "system" fn(isize, isize) -> i32, lparam: isize) -> i32;
    fn IsWindowVisible(hwnd: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, process_id: *mut u32) -> u32;
}

extern "system" fn collect_visible(hwnd: isize, lparam: isize) -> i32 {
    // SAFETY: `lparam` is the address of the `Vec<u32>` that `visible_window_pids` keeps
    // alive for the whole `EnumWindows` call, and nothing else touches it meanwhile.
    let pids = unsafe { &mut *(lparam as *mut Vec<u32>) };
    // SAFETY: `hwnd` comes from the system; both calls only read window information.
    unsafe {
        if IsWindowVisible(hwnd) != 0 {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != 0 {
                pids.push(pid);
            }
        }
    }
    1 // keep going
}

/// The ids of processes that own a visible top-level window. Read-only.
pub(crate) fn visible_window_pids() -> Option<std::collections::HashSet<u32>> {
    let mut pids: Vec<u32> = Vec::new();
    // SAFETY: the callback matches the required signature, and `pids` outlives the call.
    let ok = unsafe { EnumWindows(collect_visible, &mut pids as *mut Vec<u32> as isize) };
    (ok != 0).then(|| pids.into_iter().collect())
}

#[link(name = "kernel32")]
extern "system" {
    fn GetDiskFreeSpaceExW(
        directory: *const u16,
        free_to_caller: *mut u64,
        total: *mut u64,
        total_free: *mut u64,
    ) -> i32;
}

/// Size and free space of the drive holding `root`, in bytes. Read-only.
pub(crate) fn drive_space(root: &Path) -> Option<(u64, u64)> {
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
    let (mut caller, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `wide` is NUL-terminated and the three outputs are valid for the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut caller, &mut total, &mut free) };
    (ok != 0).then_some((total, free))
}

const DRIVE_FIXED: u32 = 3;

/// Roots of the fixed drives. Network, removable and optical drives are left out.
pub(crate) fn local_drives() -> Vec<PathBuf> {
    // SAFETY: takes no arguments and returns a bit mask of drive letters.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| format!("{}:\\", char::from(b'A' + i)))
        .filter(|root| {
            let wide: Vec<u16> = root.encode_utf16().chain([0]).collect();
            // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
            unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_FIXED }
        })
        .map(PathBuf::from)
        .collect()
}

/// This user's folder (and any others visible) inside each drive's Recycle Bin.
fn recycle_bin_roots(drives: &[PathBuf]) -> Vec<PathBuf> {
    // Each user's bin is a subfolder named after their SID; ones we cannot open are simply
    // skipped by the scanner.
    drives
        .iter()
        .filter_map(|d| std::fs::read_dir(d.join("$Recycle.Bin")).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

const TASK_NAME: &str = "Tidy scheduled scan";

fn schtasks(args: &[String]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("schtasks")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "Task Scheduler refused: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )))
    }
}

/// The `schtasks` arguments that create the task. It runs as the current user, only while
/// they are signed in, with no elevation.
fn create_task_args(program: &Path, every: Frequency, hour: u8) -> Vec<String> {
    let when: &[&str] = match every {
        Frequency::Weekly => &["/SC", "WEEKLY", "/D", "MON"],
        Frequency::Monthly => &["/SC", "MONTHLY", "/D", "1"],
        Frequency::Daily | Frequency::Off => &["/SC", "DAILY"],
    };
    let run = format!("\"{}\" {SCAN_ARG}", program.display());
    let time = format!("{hour:02}:00");
    ["/Create", "/F", "/TN", TASK_NAME, "/TR", &run, "/ST", &time]
        .iter()
        .chain(when)
        .map(|s| s.to_string())
        .collect()
}

pub(crate) fn install_schedule(program: &Path, every: Frequency, hour: u8) -> std::io::Result<()> {
    schtasks(&create_task_args(program, every, hour))
}

pub(crate) fn remove_schedule() -> std::io::Result<()> {
    let name = |verb: &str| vec![verb.to_string(), "/TN".into(), TASK_NAME.into()];
    if schtasks(&name("/Query")).is_err() {
        return Ok(()); // there is no such task
    }
    let mut delete = name("/Delete");
    delete.push("/F".into());
    schtasks(&delete)
}

pub(crate) fn targets(loc: &Locations) -> Vec<Target> {
    let local = &loc.local_data;
    let mut t = vec![Target::new(
        "win.temp",
        "Temporary files",
        "Files in your temp folder that have not been touched for a day.",
        Risk::Safe,
        DeleteMode::PermanentCache,
    )
    .with_roots([loc.temp.clone()])
    .with_min_age(DAY)];

    t.push(browser_cache_target(
        "win.browser.chrome",
        "Chrome",
        chromium_roots(
            &local.join("Google/Chrome/User Data"),
            &["Cache", "Code Cache", "GPUCache"],
        ),
    ));
    t.push(browser_cache_target(
        "win.browser.edge",
        "Edge",
        chromium_roots(
            &local.join("Microsoft/Edge/User Data"),
            &["Cache", "Code Cache", "GPUCache"],
        ),
    ));
    t.push(browser_cache_target(
        "win.browser.brave",
        "Brave",
        chromium_roots(
            &local.join("BraveSoftware/Brave-Browser/User Data"),
            &["Cache", "Code Cache", "GPUCache"],
        ),
    ));
    t.push(browser_cache_target(
        "win.browser.firefox",
        "Firefox",
        firefox_roots(&local.join("Mozilla/Firefox/Profiles"), "cache2"),
    ));

    t.push(
        Target::new(
            "win.thumbnails",
            "Thumbnail and icon cache",
            "Explorer's thumbnail and icon caches. Windows rebuilds them as needed.",
            Risk::Safe,
            DeleteMode::PermanentCache,
        )
        .with_roots([local.join("Microsoft/Windows/Explorer")])
        .with_filter(Filter::only(["thumbcache_*.db", "iconcache_*.db"])),
    );

    t.push(
        Target::new(
            "win.crash-dumps",
            "Crash dumps",
            "Memory dumps saved when applications crash. Keep them if you are debugging.",
            Risk::Review,
            DeleteMode::Trash,
        )
        .with_roots([local.join("CrashDumps")]),
    );

    t.push(
        Target::new(
            "win.wer",
            "Windows error reports",
            "Queued and archived Windows Error Reporting data.",
            Risk::Review,
            DeleteMode::Trash,
        )
        .with_roots([
            local.join("Microsoft/Windows/WER/ReportArchive"),
            local.join("Microsoft/Windows/WER/ReportQueue"),
        ]),
    );

    if !loc.local_drives.is_empty() {
        t.push(
            Target::new(
                "win.recycle-bin",
                "Recycle Bin",
                "Items you already deleted, on all local drives. Emptying the bin frees the space permanently.",
                Risk::Review,
                DeleteMode::PermanentCache,
            )
            .with_roots(recycle_bin_roots(&loc.local_drives)),
        );
    }

    if let Some(root) = &loc.system_root {
        t.push(
            Target::new(
                "win.update-cache",
                "Windows Update downloads",
                "Downloaded update files. Requires administrator rights, so Tidy cannot clean it yet.",
                Risk::Advanced,
                DeleteMode::PermanentCache,
            )
            .with_roots([root.join("SoftwareDistribution/Download")])
            .needs_elevation(),
        );
    }
    if let Some(data) = &loc.program_data {
        t.push(
            Target::new(
                "win.delivery-optimization",
                "Delivery Optimization cache",
                "Windows Update peer-sharing cache. Requires administrator rights, so Tidy cannot clean it yet.",
                Risk::Advanced,
                DeleteMode::PermanentCache,
            )
            .with_roots([data.join("Microsoft/Windows/DeliveryOptimization/Cache")])
            .needs_elevation(),
        );
    }
    t.extend(dev_targets(DevLayout {
        npm: vec![local.join("npm-cache"), loc.data.join("npm-cache")],
        yarn: vec![local.join("Yarn/Cache")],
        pip: vec![local.join("pip/Cache")],
        cargo: cargo_dirs(&loc.home),
        gradle: vec![loc.home.join(".gradle/caches")],
        go_build: vec![local.join("go-build")],
        nuget_http: vec![local.join("NuGet/v3-cache")],
        jetbrains: jetbrains_roots(&local.join("JetBrains")),
        playwright: vec![local.join("ms-playwright")],
        puppeteer: vec![loc.home.join(".cache/puppeteer")],
        maven: vec![loc.home.join(".m2/repository")],
        pnpm: vec![local.join("pnpm/store")],
    }));
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recycle_bins_are_collected_from_every_drive() {
        let tmp = tempfile::tempdir().unwrap();
        let (c, d, empty) = (
            tmp.path().join("c"),
            tmp.path().join("d"),
            tmp.path().join("e"),
        );
        for drive in [&c, &d] {
            std::fs::create_dir_all(drive.join("$Recycle.Bin/S-1-5-21")).unwrap();
        }
        std::fs::write(c.join("$Recycle.Bin/stray.txt"), b"x").unwrap();
        std::fs::create_dir_all(&empty).unwrap();

        let mut roots = recycle_bin_roots(&[c.clone(), d.clone(), empty]);
        roots.sort();
        assert_eq!(
            roots,
            [c, d].map(|p| p.join("$Recycle.Bin").join("S-1-5-21"))
        );
    }

    #[test]
    fn the_scheduled_task_runs_this_program_for_a_scan_only() {
        let args = create_task_args(
            Path::new(r"C:\Program Files\Tidy\tidy-app.exe"),
            Frequency::Weekly,
            9,
        );
        let line = args.join(" ");
        assert!(line.contains(r#""C:\Program Files\Tidy\tidy-app.exe" --scheduled-scan"#));
        assert!(line.contains("/ST 09:00") && line.contains("/SC WEEKLY /D MON"));
        assert!(!line.contains("/RL"), "never asks for elevation");
    }

    #[test]
    fn the_system_drive_is_a_local_drive() {
        let system = env_or("SystemDrive", "C:");
        let expected = format!("{}\\", system.display()).to_uppercase();
        assert!(local_drives()
            .iter()
            .any(|d| d.display().to_string() == expected));
    }
}

/// The Windows folder, from a registry key only an administrator can change. Not from
/// `%SystemRoot%`: anything running as this user can set that, and what we find here gets
/// run as administrator.
fn windows_dir() -> Option<PathBuf> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let dir: String = winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value("SystemRoot"))
        .ok()?;
    Some(PathBuf::from(dir)).filter(|d| d.is_absolute())
}

pub(crate) fn system_tasks() -> Vec<Task> {
    let Some(windows) = windows_dir() else {
        return Vec::new();
    };
    let system32 = windows.join("System32");
    // "C:" from "C:\Windows".
    let drive: String = windows.to_string_lossy().chars().take(2).collect();
    let tasks = vec![
        Task {
            id: "windows-components",
            name: "Old Windows Update files",
            description: "Removes superseded versions of Windows components that updates left behind. It can take several minutes.",
            warning: "You may no longer be able to uninstall updates that are already installed.",
            interactive: false,
            program: system32.join("Dism.exe"),
            args: ["/Online", "/Cleanup-Image", "/StartComponentCleanup"]
                .map(String::from)
                .to_vec(),
        },
        Task {
            id: "disk-cleanup",
            name: "Windows Disk Cleanup",
            description: "Opens Windows' own Disk Cleanup, including system files such as previous Windows installations and update leftovers. You tick what to remove there.",
            warning: "What you remove there is gone for good. Removing a previous Windows installation means you cannot go back to it.",
            interactive: true,
            program: system32.join("cleanmgr.exe"),
            args: vec!["/d".into(), drive],
        },
    ];
    tasks.into_iter().filter(|t| t.program.is_file()).collect()
}

/// What the script below exits with when the permission prompt is declined
/// (`ERROR_CANCELLED`).
const DECLINED: i32 = 1223;

/// A PowerShell single-quoted string.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Starts `program` through the UAC prompt, waits, and passes its exit code on. A declined
/// prompt is recognized by its error number, which does not change with the language.
/// The arguments are joined with spaces, so none may contain one.
fn elevation_script(program: &Path, args: &[String]) -> String {
    format!(
        "$i = New-Object System.Diagnostics.ProcessStartInfo; \
         $i.FileName = {}; $i.Arguments = {}; $i.Verb = 'runas'; $i.UseShellExecute = $true; \
         try {{ $p = [System.Diagnostics.Process]::Start($i); $p.WaitForExit(); exit $p.ExitCode }} \
         catch {{ $e = $_.Exception.GetBaseException(); if ($e.NativeErrorCode -eq {DECLINED}) {{ exit {DECLINED} }}; exit 1 }}",
        ps_quote(&program.to_string_lossy()),
        ps_quote(&args.join(" "))
    )
}

pub(crate) fn run_elevated(program: &Path, args: &[String]) -> std::io::Result<Exit> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let powershell = windows_dir()
        .ok_or_else(|| std::io::Error::other("could not find the Windows folder"))?
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let status = std::process::Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(elevation_script(program, args))
        // Inherited from PowerShell 7, this makes Windows PowerShell load the wrong modules.
        .env_remove("PSModulePath")
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    match status.code() {
        Some(DECLINED) => Ok(Exit::Declined),
        Some(code) => Ok(Exit::Code(code)),
        None => Err(std::io::Error::other("the tool ended unexpectedly")),
    }
}

#[cfg(test)]
mod elevation_tests {
    use super::*;

    #[test]
    fn the_script_quotes_what_it_is_given() {
        let s = elevation_script(
            Path::new(r"C:\Odd 'dir'\tool.exe"),
            &["/a".into(), "b';calc;'".into()],
        );
        assert!(s.contains(r"$i.FileName = 'C:\Odd ''dir''\tool.exe';"));
        assert!(s.contains("$i.Arguments = '/a b'';calc;''';"));
        assert!(s.contains("$i.Verb = 'runas';"));
    }

    #[test]
    fn no_real_argument_contains_a_space() {
        for t in system_tasks() {
            assert!(t.args.iter().all(|a| !a.contains(' ')), "{}", t.id);
        }
    }

    /// Runs the real script without the `runas` verb, so nothing is elevated, to check
    /// that Windows PowerShell accepts it and passes the exit code on.
    #[test]
    fn the_script_passes_the_exit_code_on() {
        let windows = windows_dir().unwrap();
        let script = elevation_script(
            &windows.join(r"System32\cmd.exe"),
            &["/c".into(), "exit".into(), "7".into()],
        )
        .replace("$i.Verb = 'runas'; ", "");
        assert!(!script.contains("runas"));
        let status = std::process::Command::new(
            windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        )
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .env_remove("PSModulePath")
        .status()
        .unwrap();
        assert_eq!(status.code(), Some(7));
    }
}
