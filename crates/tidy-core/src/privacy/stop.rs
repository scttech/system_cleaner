//! Stopping a browser that is only running in the background.
//!
//! Chromium browsers can keep a process alive with no window after the last window is
//! closed. It holds the cookie and history files open, and people cannot see it to close
//! it. This is the one place Tidy stops a process, and it is narrow:
//!
//! - only Chrome, Edge and Brave, on Windows (the only place we can tell whether a
//!   program has a window; Chromium and Chrome share a process name on Linux);
//! - only when none of the browser's processes owns a visible window, so no open tab or
//!   unsaved page can be lost (this is checked again at the moment of stopping);
//! - only on request, and the UI names the browser, never a process.
//!
//! Every stop is written to the audit log.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, Instant};

use sysinfo::{Pid, ProcessesToUpdate, System};
use thiserror::Error;

use super::browsers::Browser;
use crate::audit::{AuditAction, AuditError, AuditLog, AuditOutcome, AuditRecord};

#[derive(Debug, Error)]
pub enum StopError {
    #[error("Tidy cannot stop {0}")]
    NotStoppable(&'static str),
    #[error("{0} is not running")]
    NotRunning(&'static str),
    #[error("{0} has a window open. Close it yourself so nothing is lost.")]
    HasWindows(&'static str),
    #[error("could not check which programs have windows open")]
    Unknown,
    #[error("could not write the audit log: {0}")]
    Audit(#[from] AuditError),
}

/// Browsers this module may ever stop.
fn stoppable(browser: Browser) -> bool {
    cfg!(windows) && matches!(browser, Browser::Chrome | Browser::Edge | Browser::Brave)
}

/// The ids of `browser`'s processes among `procs` (id, name).
fn its_processes(browser: Browser, procs: &[(u32, String)]) -> Vec<u32> {
    procs
        .iter()
        .filter(|(_, name)| {
            let n = name.to_lowercase();
            let n = n.strip_suffix(".exe").unwrap_or(&n);
            browser.process_names().contains(&n)
        })
        .map(|(pid, _)| *pid)
        .collect()
}

/// True if the browser has processes and none of them owns a visible window.
fn only_in_background(mine: &[u32], visible: &HashSet<u32>) -> bool {
    !mine.is_empty() && !mine.iter().any(|p| visible.contains(p))
}

fn processes(sys: &mut System) -> Vec<(u32, String)> {
    sys.refresh_processes(ProcessesToUpdate::All, true);
    sys.processes()
        .iter()
        .map(|(pid, p)| (pid.as_u32(), p.name().to_string_lossy().into_owned()))
        .collect()
}

/// The browsers that are running but have no window, so Tidy could stop them. Read-only.
pub fn background_only() -> Vec<Browser> {
    let Some(visible) = crate::platform::visible_window_pids() else {
        return Vec::new();
    };
    let Ok(mut sys) = System::new() else {
        return Vec::new();
    };
    let procs = processes(&mut sys);
    Browser::ALL
        .into_iter()
        .filter(|b| stoppable(*b) && only_in_background(&its_processes(*b, &procs), &visible))
        .collect()
}

/// Stops every process of `browser`, if it has no window open. Returns how many it ended.
pub fn stop(browser: Browser, audit: &AuditLog) -> Result<usize, StopError> {
    let name = browser.name();
    if !stoppable(browser) {
        return Err(StopError::NotStoppable(name));
    }
    let visible = crate::platform::visible_window_pids().ok_or(StopError::Unknown)?;
    let mut sys = System::new().map_err(|_| StopError::Unknown)?;
    let mine = its_processes(browser, &processes(&mut sys));
    if mine.is_empty() {
        return Err(StopError::NotRunning(name));
    }
    if !only_in_background(&mine, &visible) {
        return Err(StopError::HasWindows(name));
    }

    let record =
        |outcome| AuditRecord::new(AuditAction::StopBrowser, Path::new(name), 0, None, outcome);
    audit.append(&record(AuditOutcome::Started))?;
    let mut ended = 0;
    for pid in &mine {
        if let Some(p) = sys.process(Pid::from_u32(*pid)) {
            if p.kill() {
                ended += 1;
            }
        }
    }
    // Give Windows a moment to let go of the files.
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        let left = its_processes(browser, &processes(&mut sys));
        if left.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let outcome = if ended > 0 {
        AuditOutcome::Done
    } else {
        AuditOutcome::Error
    };
    audit.append(&record(outcome))?;
    Ok(ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn procs(list: &[(u32, &str)]) -> Vec<(u32, String)> {
        list.iter().map(|(p, n)| (*p, n.to_string())).collect()
    }

    #[test]
    fn finds_only_that_browsers_processes() {
        let all = procs(&[
            (1, "msedge.exe"),
            (2, "MSEDGE.EXE"),
            (3, "chrome.exe"),
            (4, "msedgewebview2.exe"),
        ]);
        assert_eq!(its_processes(Browser::Edge, &all), vec![1, 2]);
        assert_eq!(its_processes(Browser::Chrome, &all), vec![3]);
        assert!(its_processes(Browser::Brave, &all).is_empty());
    }

    #[test]
    fn background_only_means_running_with_no_visible_window() {
        let visible: HashSet<u32> = [10, 11].into_iter().collect();
        assert!(only_in_background(&[1, 2], &visible));
        assert!(
            !only_in_background(&[1, 10], &visible),
            "one window is enough"
        );
        assert!(
            !only_in_background(&[], &visible),
            "not running is not background"
        );
    }

    #[test]
    fn firefox_and_chromium_are_never_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let audit = AuditLog::open(dir.path().join("audit.jsonl")).unwrap();
        for b in [Browser::Firefox, Browser::Chromium] {
            assert!(matches!(stop(b, &audit), Err(StopError::NotStoppable(_))));
        }
    }

    #[cfg(windows)]
    #[test]
    fn can_ask_windows_which_programs_have_windows() {
        assert!(crate::platform::visible_window_pids().is_some());
    }
}

#[cfg(all(test, windows))]
mod machine {
    /// Read-only: prints which browsers are running with no window. Run by hand.
    #[test]
    #[ignore]
    fn show_background_browsers() {
        let found: Vec<_> = super::background_only().iter().map(|b| b.id()).collect();
        println!("background-only browsers: {found:?}");
    }
}
