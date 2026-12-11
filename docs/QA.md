# Manual QA

Run this before each release, using the installers from the **Installers** workflow.

**Use a virtual machine or a spare computer for every cleaning step.** Never test cleaning on a machine whose files you care about. Take a snapshot first so you can roll back.

## One-time setup: the update key

Installed copies only accept updates signed with your key. Do this once, before the first release that people will install.

1. In `app/`, run `npm run tauri signer generate -- -w ~/.tauri/tidy.key` and choose a password.
2. Paste the **public** key (the contents of `tidy.key.pub`) into `plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json`, and commit it.
3. In the GitHub repository, under **Settings → Secrets and variables → Actions**, add `TAURI_SIGNING_PRIVATE_KEY` (the contents of `tidy.key`) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`.
4. Keep a backup of the private key and password somewhere safe, and never commit them. If they are lost, installed copies can never update again and people have to reinstall by hand.

The repository's releases must be public, because installed copies download from them without signing in.

## Releasing

1. Set the version in `Cargo.toml`, `app/src-tauri/Cargo.toml`, `app/src-tauri/tauri.conf.json` and `app/package.json`, and update both lock files.
2. In `CHANGELOG.md`, add a section for the version and replace "Unreleased" with the date.
3. Check that CI passes, then tag and push: `git tag v0.1.0` and `git push origin v0.1.0`.
4. Wait for the **Installers** workflow. It creates a draft release.
5. Run the checks below on the draft's installers.
6. Publish the draft on the Releases page, as a normal release: installed copies do not see pre-releases. If something failed, delete the draft and the tag, fix it, and start again.

## Platforms

| Platform | Installer | Tester | Date | Result |
|---|---|---|---|---|
| Windows 10 | `.exe` | | | |
| Windows 11 | `.exe` | | | |
| macOS 12+ (Intel) | `.dmg` | | | |
| macOS 12+ (Apple Silicon) | `.dmg` | | | |
| Ubuntu 22.04+ | `.deb` | | | |
| Ubuntu 22.04+ | `.AppImage` | | | |
| Fedora (current) | `.AppImage` | | | |

## Test data

Before testing, create on the test machine:

- some files in the temp folder, dated more than a few days old, and one new one;
- a browser cache (browse a few sites, then close the browser);
- two or three identical files in a folder under your home directory;
- one item in the Trash or Recycle Bin;
- a folder of your own documents that must survive everything.

## Checklist

### Install
- [ ] Installs without asking for an administrator password (Windows, AppImage). `.deb` installation needs one; that is expected.
- [ ] The unsigned-app warning appears and the app can still be opened (Windows: **More info**, **Run anyway**. macOS: open once, then **System Settings**, **Privacy & Security**, **Open Anyway**).
- [ ] The Tidy icon shows in the Start menu, Dock or app launcher, and in the window.

### First run
- [ ] The welcome screen appears; **Continue** is disabled until the box is ticked; **Quit** closes the app.
- [ ] After accepting, relaunching goes straight to the Dashboard.

### Scan and clean
- [ ] Scan finishes, shows sizes, and changes nothing.
- [ ] Cancel during a scan works.
- [ ] Only Safe categories are ticked on the Review screen.
- [ ] **Preview only** changes nothing.
- [ ] **Clean now** removes the old temp files, keeps the new one, and reports what it skipped.
- [ ] With the browser open, files in use are skipped.
- [ ] Your documents folder is untouched.

### Duplicates
- [ ] The identical files are found; the last copy in a group cannot be ticked.
- [ ] Identical files under a folder that holds a `.git` folder are not listed, unless you choose that folder or turn on **Search inside git project folders** in Advanced settings.
- [ ] Removed copies are in the Trash or Recycle Bin and can be restored.

### Old files
- [ ] Searching a folder lists only large files older than the chosen age, with nothing ticked.
- [ ] **Preview only** changes nothing. **Move to Trash** moves just the ticked files, and they can be restored.

### Privacy

- [ ] An open browser is shown as open and cannot be ticked. After closing it and pressing **Check again**, it can.
- [ ] Clearing cookies signs you out of websites; passwords and bookmarks are still there.
- [ ] The browser starts normally afterwards.
- [ ] Windows: with Edge or Chrome running with no window (background mode), **Stop** appears for it. After confirming, it can be ticked. With a window open, **Stop** does not appear. The audit log records the stop.

### System cleanup (Windows and Linux)
These really remove system files. Use a test machine or virtual machine you can afford to roll back.
- [ ] The screen is hidden until turned on in **Settings → Advanced settings**, and **Restore defaults** hides it again.
- [ ] **Run…** shows a warning; **Cancel** does nothing.
- [ ] Answering **No** at the permission prompt reports that nothing was changed.
- [ ] Windows: the prompt names **Microsoft Windows** as publisher. Old Windows Update files runs to completion; Disk Cleanup opens with system files listed.
- [ ] Linux: each task asks for a password and reports **Done**.
- [ ] The audit log has an entry for the start and the result.

### Broken shortcuts (Windows)
- [ ] A broken shortcut in your own folders can be ticked and moved to the Recycle Bin, and restored.
- [ ] A broken all-users shortcut cannot be ticked, and its **Show in folder** link opens File Explorer with it selected. Deleting it there asks Windows for administrator permission.

### Startup and history
- [ ] Turning a startup entry off and on works, and is reflected by the operating system's own startup settings after a restart.
- [ ] History lists the change, and undo restores it.
- [ ] Windows: an entry pointing at a deleted program offers **Remove…**; one whose program exists does not. After removing, it is gone from Task Manager's startup list, and undo in History brings it back.
- [ ] Windows: an entry whose command is empty or just `""` also offers **Remove…**, saying it starts nothing.

### General
- [ ] Settings survive a restart. An excluded folder is never cleaned.
- [ ] Light and dark themes are both readable.
- [ ] The whole app can be used with the keyboard only.
- [ ] A screen reader (Narrator, VoiceOver or Orca) announces buttons, checkboxes and progress sensibly.

### Scheduled scans and email
- [ ] Saving a daily schedule creates it (Windows: "Tidy scheduled scan" in Task Scheduler; macOS: `launchctl list`; Linux: `systemctl --user list-timers`).
- [ ] Running it from there opens no window, removes nothing, and the Dashboard then shows the result on the next launch.
- [ ] **Send test email** arrives, using an app password. A wrong password shows an error.
- [ ] With email on, a scheduled run delivers the report, and it contains no file names.
- [ ] The password is not in `settings.json`. **Remove saved password** removes it from the system keychain.
- [ ] Choosing **Never** removes or disables the schedule.

### Crash notice
Put this in `crash.json` in Tidy's data folder (Windows `%APPDATA%\Tidy`, macOS `~/Library/Application Support/Tidy`, Linux `~/.local/share/Tidy`):

```json
{ "time": "2026-01-01T00:00:00Z", "version": "0.0.1", "os": "test", "message": "test crash", "location": null }
```

- [ ] The next launch shows the notice with those details.
- [ ] After **Dismiss** and a relaunch it does not come back.

### Updating
Needs two releases: install the older one, then publish the newer.
- [ ] **About → Check for updates** finds the new version and shows its notes.
- [ ] **Install and restart** updates Tidy; settings, history and any schedule are still there.
- [ ] With "Check for updates when Tidy starts" off, no notice appears on launch. With it on, it does.
- [ ] Offline, checking shows an error and the rest of Tidy works.
- [ ] The `.deb` install says it cannot update itself and offers the download page.

### Uninstall
- [ ] The app uninstalls cleanly. Tidy's data folder (settings, audit log) may remain.
