//! Broken-shortcut report (read-only). Windows `.lnk` files whose target no longer exists.
//!
//! This module only looks. Removing the ones a person picks is done by
//! [`crate::shortcut_clean`].
//!
//! A shortcut is only called broken when it has a plain local target, the drive that target
//! is on is there, and the OS says the target is *not found*. Shortcuts to network
//! locations, unplugged drives, apps (shell items), or whose target cannot be read reliably
//! are left out rather than guessed about.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::definitely_missing;
use crate::plan::PlanPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Location {
    Desktop,
    StartMenu,
    /// Windows' "recent files" list. Entries here are history, not launchers.
    Recent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokenShortcut {
    pub shortcut: PlanPath,
    pub target: String,
    pub location: Location,
    /// Whether Tidy can remove it if asked (see [`crate::shortcut_clean`]).
    #[serde(default)]
    pub removable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutReport {
    /// Shortcut files examined.
    pub checked: u64,
    /// Examined but not judged (network, app, or unreadable targets).
    pub not_judged: u64,
    pub broken: Vec<BrokenShortcut>,
    pub note: String,
}

impl ShortcutReport {
    pub fn count(&self, location: Location) -> usize {
        self.broken
            .iter()
            .filter(|b| b.location == location)
            .count()
    }
}

const NOTE: &str = "Broken shortcuts are harmless leftovers, usually from uninstalled programs. They do not slow your PC down, and the Recent list is just history Windows trims itself. Tidy only removes them if you ask, and moves them to the Recycle Bin.";
const MAX_LNK_BYTES: u64 = 1 << 20;
const MAX_DEPTH: usize = 8;

fn u16_at(b: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
}

fn c_string(b: &[u8], start: usize) -> Option<&[u8]> {
    let rest = b.get(start..)?;
    let end = rest.iter().position(|&c| c == 0)?;
    Some(&rest[..end])
}

fn utf16_string(b: &[u8], start: usize) -> Option<String> {
    let rest = b.get(start..)?;
    let units: Vec<u16> = rest
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    // No terminator means the data was cut off.
    (units.len() * 2 < rest.len()).then(|| String::from_utf16_lossy(&units))
}

/// The local target path stored in a `.lnk` file, if it has a plain one that can be read
/// reliably. `None` for anything else (network targets, apps, malformed data).
pub fn parse_lnk_target(bytes: &[u8]) -> Option<String> {
    if u32_at(bytes, 0)? != 0x4C {
        return None;
    }
    let flags = u32_at(bytes, 0x14)?;
    let mut pos = 0x4C;
    if flags & 0x1 != 0 {
        pos += 2 + u16_at(bytes, pos)?; // LinkTargetIDList
    }
    if flags & 0x2 == 0 {
        return None; // no LinkInfo: nothing local to check
    }
    let info = bytes.get(pos..)?;
    let size = u32_at(info, 0)?;
    let info = info.get(..size)?;
    let header = u32_at(info, 4)?;
    let li_flags = u32_at(info, 8)?;
    if li_flags & 0x1 == 0 {
        return None; // network-only target
    }
    let base_off = u32_at(info, 16)?;
    let suffix_off = u32_at(info, 24)?;
    if header >= 0x24 {
        let base_u = u32_at(info, 28)?;
        let suffix_u = u32_at(info, 32)?;
        if base_u != 0 {
            let base = utf16_string(info, base_u)?;
            let suffix = if suffix_u != 0 {
                utf16_string(info, suffix_u)?
            } else {
                String::new()
            };
            return Some(base + &suffix);
        }
    }
    // ANSI only: refuse anything outside ASCII, since the code page is unknown and a
    // misread name would look "missing".
    let base = c_string(info, base_off)?;
    let suffix = c_string(info, suffix_off).unwrap_or(&[]);
    if !base.is_ascii() || !suffix.is_ascii() || base.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(base).into_owned() + &String::from_utf8_lossy(suffix))
}

pub(crate) fn is_lnk(p: &Path) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
}

/// Whether the drive (or filesystem root) that `target` is on can be seen at all. A file on
/// an unplugged drive is not "gone".
fn drive_present(target: &Path) -> bool {
    use std::path::Component;
    let root: PathBuf = target
        .components()
        .take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
        .collect();
    !root.as_os_str().is_empty() && root.exists()
}

/// What the shortcut at `path` points to, if that is definitely gone.
pub(crate) fn broken_target(path: &Path) -> Option<String> {
    let target = parse_lnk_target(&fs::read(path).ok()?)?;
    let t = Path::new(&target);
    (drive_present(t) && definitely_missing(t)).then_some(target)
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        let p = e.path();
        if crate::platform::is_link(&md) {
            continue;
        }
        if md.is_dir() {
            if depth < MAX_DEPTH {
                collect(&p, depth + 1, out);
            }
        } else if md.is_file() && md.len() <= MAX_LNK_BYTES && is_lnk(&p) {
            out.push(p);
        }
    }
}

/// Examines every `.lnk` beneath the given folders. Platform independent (and so testable);
/// [`report`] supplies the real locations.
pub fn scan_dirs(dirs: &[(Location, PathBuf)]) -> ShortcutReport {
    let mut r = ShortcutReport {
        checked: 0,
        not_judged: 0,
        broken: Vec::new(),
        note: NOTE.into(),
    };
    for (loc, dir) in dirs {
        let mut files = Vec::new();
        collect(dir, 0, &mut files);
        for f in files {
            r.checked += 1;
            let target = fs::read(&f).ok().and_then(|b| parse_lnk_target(&b));
            match target {
                Some(t) if !drive_present(Path::new(&t)) => r.not_judged += 1,
                Some(t) if definitely_missing(Path::new(&t)) => r.broken.push(BrokenShortcut {
                    shortcut: f.into(),
                    target: t,
                    location: *loc,
                    removable: false,
                }),
                Some(_) => {}
                None => r.not_judged += 1,
            }
        }
    }
    r.broken
        .sort_by(|a, b| (a.location as u8, &a.shortcut.0).cmp(&(b.location as u8, &b.shortcut.0)));
    r
}

/// Reads the real shortcut folders. `None` where shortcuts in this form do not exist.
pub fn report() -> Option<ShortcutReport> {
    #[cfg(windows)]
    {
        let env = |v: &str| std::env::var_os(v).map(PathBuf::from);
        let mut dirs = Vec::new();
        if let Some(d) = dirs::desktop_dir() {
            dirs.push((Location::Desktop, d));
        }
        if let Some(p) = env("PUBLIC") {
            dirs.push((Location::Desktop, p.join("Desktop")));
        }
        let start = ["Microsoft", "Windows", "Start Menu", "Programs"];
        if let Some(a) = env("APPDATA") {
            dirs.push((Location::StartMenu, start.iter().fold(a, |p, s| p.join(s))));
        }
        if let Some(a) = env("ProgramData") {
            dirs.push((Location::StartMenu, start.iter().fold(a, |p, s| p.join(s))));
        }
        if let Some(a) = env("APPDATA") {
            dirs.push((
                Location::Recent,
                a.join("Microsoft").join("Windows").join("Recent"),
            ));
        }
        let mut r = scan_dirs(&dirs);
        if let Some(own) = crate::shortcut_clean::ShortcutDirs::system() {
            for b in &mut r.broken {
                b.removable = own.allows(&b.shortcut.0);
            }
        }
        Some(r)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds a minimal `.lnk` with a local target. `unicode` adds the Unicode path fields.
    pub(crate) fn lnk(base: &str, suffix: &str, unicode: bool, id_list: bool) -> Vec<u8> {
        let mut out = vec![0u8; 0x4C];
        out[0] = 0x4C;
        let mut flags = 0x2u32;
        if id_list {
            flags |= 0x1;
        }
        out[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        if id_list {
            out.extend_from_slice(&4u16.to_le_bytes());
            out.extend_from_slice(&[1, 2, 3, 4]);
        }
        let header: u32 = if unicode { 0x24 } else { 0x1C };
        let mut info = vec![0u8; header as usize];
        info[4..8].copy_from_slice(&header.to_le_bytes());
        info[8..12].copy_from_slice(&1u32.to_le_bytes());
        let base_off = info.len() as u32;
        info.extend_from_slice(base.as_bytes());
        info.push(0);
        let suffix_off = info.len() as u32;
        info.extend_from_slice(suffix.as_bytes());
        info.push(0);
        info[16..20].copy_from_slice(&base_off.to_le_bytes());
        info[24..28].copy_from_slice(&suffix_off.to_le_bytes());
        if unicode {
            let bu = info.len() as u32;
            for u in base.encode_utf16().chain([0]) {
                info.extend_from_slice(&u.to_le_bytes());
            }
            let su = info.len() as u32;
            for u in suffix.encode_utf16().chain([0]) {
                info.extend_from_slice(&u.to_le_bytes());
            }
            info[28..32].copy_from_slice(&bu.to_le_bytes());
            info[32..36].copy_from_slice(&su.to_le_bytes());
        }
        let size = info.len() as u32;
        info[0..4].copy_from_slice(&size.to_le_bytes());
        out.extend(info);
        out
    }

    #[test]
    fn parses_ansi_and_unicode_targets_with_and_without_id_list() {
        for id in [false, true] {
            assert_eq!(
                parse_lnk_target(&lnk(r"C:\Apps\Tool", r"\tool.exe", false, id)).as_deref(),
                Some(r"C:\Apps\Tool\tool.exe")
            );
            assert_eq!(
                parse_lnk_target(&lnk(r"C:\Apps\Tool", r"\tool.exe", true, id)).as_deref(),
                Some(r"C:\Apps\Tool\tool.exe")
            );
        }
    }

    #[test]
    fn unicode_names_are_read_exactly_but_non_ascii_ansi_is_refused() {
        assert_eq!(
            parse_lnk_target(&lnk(r"C:\Café", r"\x.exe", true, false)).as_deref(),
            Some(r"C:\Café\x.exe")
        );
        assert_eq!(
            parse_lnk_target(&lnk("C:\\Caf\u{e9}", r"\x.exe", false, false)),
            None
        );
    }

    #[test]
    fn malformed_and_unsupported_data_is_not_judged() {
        assert_eq!(parse_lnk_target(&[]), None);
        assert_eq!(parse_lnk_target(b"not a shortcut at all, just text"), None);
        let mut v = lnk(r"C:\a", r"\b", true, true);
        for cut in [0x10, 0x4C, 0x50, 0x60, v.len() - 3] {
            assert_eq!(parse_lnk_target(&v[..cut]), None, "cut at {cut}");
        }
        v[0x14] = 0; // no LinkInfo flag
        assert_eq!(parse_lnk_target(&v), None);
        let mut net = lnk(r"C:\a", r"\b", true, false);
        net[0x4C + 8] = 0; // LinkInfo flags: no local base path
        assert_eq!(parse_lnk_target(&net), None);
    }

    #[test]
    fn only_targets_that_are_not_found_are_broken() {
        let d = tempfile::tempdir().unwrap();
        let live = d.path().join("live.exe");
        fs::write(&live, b"x").unwrap();
        let gone = d.path().join("gone.exe");
        let desk = d.path().join("desk");
        fs::create_dir_all(desk.join("sub")).unwrap();
        let put = |p: PathBuf, target: &Path| {
            let t = target.to_string_lossy().into_owned();
            fs::write(p, lnk(&t, "", true, false)).unwrap();
        };
        put(desk.join("ok.lnk"), &live);
        put(desk.join("sub/broken.LNK"), &gone);
        fs::write(desk.join("junk.lnk"), b"garbage").unwrap();
        fs::write(desk.join("note.txt"), b"ignored").unwrap();
        let recent = d.path().join("recent");
        fs::create_dir_all(&recent).unwrap();
        put(recent.join("old.lnk"), &gone);

        let r = scan_dirs(&[(Location::Desktop, desk), (Location::Recent, recent)]);
        assert_eq!(r.checked, 4);
        assert_eq!(r.not_judged, 1);
        assert_eq!(r.broken.len(), 2);
        assert_eq!(r.count(Location::Desktop), 1);
        assert_eq!(r.count(Location::Recent), 1);
        assert_eq!(r.broken[0].target, gone.to_string_lossy());
        assert!(r.note.contains("only removes them if you ask"));
    }

    #[test]
    fn a_target_on_a_drive_that_is_not_there_is_not_called_broken() {
        assert!(drive_present(&std::env::temp_dir().join("nothing-here")));
        assert!(!drive_present(Path::new("relative/path")));
        #[cfg(windows)]
        {
            let used = crate::platform::local_drives();
            let free = ('D'..='Z')
                .map(|c| PathBuf::from(format!("{c}:\\")))
                .find(|d| !used.contains(d) && !d.exists())
                .expect("an unused drive letter");
            let d = tempfile::tempdir().unwrap();
            let target = free.join("app.exe").to_string_lossy().into_owned();
            fs::write(d.path().join("usb.lnk"), lnk(&target, "", true, false)).unwrap();
            let r = scan_dirs(&[(Location::Desktop, d.path().to_path_buf())]);
            assert_eq!((r.broken.len(), r.not_judged), (0, 1));
        }
    }

    #[test]
    fn missing_folders_and_json_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let r = scan_dirs(&[(Location::StartMenu, d.path().join("nope"))]);
        assert_eq!((r.checked, r.broken.len()), (0, 0));
        let back: ShortcutReport =
            serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }
}
