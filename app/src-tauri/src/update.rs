//! Updating the app itself, with the Tauri updater.
//!
//! This is one of the two things in Tidy that use the network, and it only happens when the
//! person asks, or has turned on checking at startup. Nothing is installed without a click,
//! and the plugin refuses any download that is not signed with the key whose public half is
//! in `tauri.conf.json`.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::state::Shared;
use crate::{err, Res};

const DOWNLOAD_PAGE: &str = "https://github.com/scttech/system_cleaner/releases";

/// The update found by the last check, waiting for the person to install it.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Serialize)]
pub struct Support {
    /// Why this copy cannot update itself, if it cannot.
    problem: Option<&'static str>,
    download_page: &'static str,
}

#[derive(Serialize)]
pub struct Available {
    version: String,
    notes: Option<String>,
}

fn problem(public_key: &str, linux: bool, appimage: bool) -> Option<&'static str> {
    if public_key.trim().is_empty() {
        Some("This copy of Tidy was built without an update key, so it cannot update itself.")
    } else if linux && !appimage {
        // Replacing an installed package needs administrator rights, which Tidy never asks for.
        Some("This copy of Tidy was installed from a package, so it cannot update itself.")
    } else {
        None
    }
}

fn current_problem(app: &AppHandle) -> Option<&'static str> {
    let key = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .unwrap_or_default();
    problem(
        key,
        cfg!(target_os = "linux"),
        std::env::var_os("APPIMAGE").is_some(),
    )
}

#[tauri::command]
pub fn update_support(app: AppHandle) -> Support {
    Support {
        problem: current_problem(&app),
        download_page: DOWNLOAD_PAGE,
    }
}

/// Asks whether there is a newer version. `None` means this one is current.
#[tauri::command]
pub async fn check_update(app: AppHandle, pending: State<'_, Pending>) -> Res<Option<Available>> {
    if let Some(p) = current_problem(&app) {
        return Err(p.into());
    }
    let found = app
        .updater()
        .map_err(err)?
        .check()
        .await
        .map_err(|e| format!("Could not check for updates: {e}"))?;
    let available = found.as_ref().map(|u| Available {
        version: u.version.clone(),
        notes: u.body.clone(),
    });
    *pending.0.lock().unwrap() = found;
    Ok(available)
}

fn not_while_busy(s: &Shared) -> Res<()> {
    if s.busy() {
        return Err("Wait for the current operation to finish, then install the update.".into());
    }
    Ok(())
}

/// Downloads the update found by `check_update`, installs it and restarts.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    s: State<'_, Shared>,
    pending: State<'_, Pending>,
) -> Res<()> {
    not_while_busy(&s)?;
    let update = pending
        .0
        .lock()
        .unwrap()
        .clone()
        .ok_or("check for updates first")?;
    let download = update
        .download(|_, _| {}, || {})
        .await
        .map_err(|e| format!("Could not download the update: {e}"))?;
    // Installing closes Tidy, which must not happen in the middle of a cleanup.
    not_while_busy(&s)?;
    update
        .install(download)
        .map_err(|e| format!("Could not install the update: {e}"))?;
    // On Windows the installer has already closed Tidy by now.
    app.restart();
}

#[tauri::command]
pub fn open_download_page() -> Res<()> {
    tauri_plugin_opener::open_url(DOWNLOAD_PAGE, None::<&str>).map_err(err)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plugin reads this at launch, so a mistake in it would stop the app opening.
    #[test]
    fn the_updater_config_is_one_the_plugin_accepts() {
        let all: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let config: tauri_plugin_updater::Config =
            serde_json::from_value(all["plugins"]["updater"].clone()).unwrap();
        assert!(!config.endpoints.is_empty());
        assert!(config.endpoints.iter().all(|u| u.scheme() == "https"));
        assert!(!config.allow_downgrades);
    }

    #[test]
    fn a_build_without_a_key_never_updates() {
        assert!(problem("", false, false).is_some());
        assert!(problem("  ", true, true).is_some());
    }

    #[test]
    fn linux_packages_cannot_update_themselves_but_appimages_can() {
        assert!(problem("key", true, false).is_some());
        assert!(problem("key", true, true).is_none());
        assert!(problem("key", false, false).is_none());
    }
}
