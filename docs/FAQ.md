# Frequently asked questions

## Is it safe?

Tidy is built to be cautious, but no cleanup tool can promise it will never remove something you wanted. Keep backups of anything important.

- **Scanning changes nothing.** You see what was found, choose what goes, and confirm.
- **It only looks in known places.** Tidy cleans a fixed list of folders (below). It does not guess what else might be junk.
- **Your documents are off limits.** Cleanup never touches Documents, Pictures, Desktop or system folders. The duplicate finder looks only in folders you pick.
- **Links are not followed** out of a folder being cleaned.
- **Files in use are skipped** on Windows and Linux. macOS gives no simple way to check, so close other apps first.
- **Everything is logged.** An audit log on your computer records each action.

The full rules are in [SAFETY.md](SAFETY.md).

## What does it delete?

**Safe** items are selected for you. **Review** items are not: you have to tick them. "Permanent" means it cannot be undone; "Trash" means you can restore it from your Trash or Recycle Bin.

### Windows

| What | Where | Level | How |
|---|---|---|---|
| Temporary files older than a day | your temp folder | Safe | Permanent |
| Chrome, Edge, Brave and Firefox caches | each browser's cache folders | Safe | Permanent |
| Thumbnail and icon caches | Explorer's cache files | Safe | Permanent |
| Crash dumps | `%LOCALAPPDATA%\CrashDumps` | Review | Trash |
| Error reports | Windows Error Reporting folders in your profile | Review | Trash |
| Recycle Bin contents | Recycle Bin on each local drive (not network or removable drives) | Review | Permanent |

Windows Update downloads and the Delivery Optimization cache need administrator rights, so Tidy cannot clean them. They are only shown if you turn on Advanced categories.

### macOS

| What | Where | Level | How |
|---|---|---|---|
| App caches untouched for a week | `~/Library/Caches` | Safe | Permanent |
| Chrome, Brave and Firefox caches | each browser's cache folders | Safe | Permanent |
| Logs older than a week | `~/Library/Logs` | Review | Trash |
| Xcode build data | `~/Library/Developer/Xcode/DerivedData` | Review | Permanent |
| Trash contents | `~/.Trash` | Review | Permanent |

### Linux

| What | Where | Level | How |
|---|---|---|---|
| App caches untouched for a week | `~/.cache` | Safe | Permanent |
| Chrome, Chromium, Brave and Firefox caches | each browser's cache folders | Safe | Permanent |
| Your own temp files untouched for a week | the temp folder | Safe | Permanent |
| Trash contents | `~/.local/share/Trash` | Review | Permanent |

### Developer caches (all systems)

All are **Review**, and only files older than a week are included.

| What | How | After cleaning |
|---|---|---|
| npm, Yarn, pip, Cargo caches | Permanent | Packages are downloaded again |
| NuGet download cache | Permanent | Restores are slightly slower at first |
| Go build cache | Permanent | The next build is much slower |
| Gradle caches | Permanent | Everything is downloaded and rebuilt; can take many minutes |
| JetBrains IDE caches and indexes | Permanent | Projects are re-indexed |
| Playwright and Puppeteer browsers | Permanent | Large downloads; tests fail until reinstalled |
| Maven local repository | Trash | **May hold your own builds that exist nowhere else.** Check before emptying the Trash |
| pnpm store | Trash | May free much less space than shown |

## Which folders does the duplicate finder skip?

Folders whose name starts with a dot (such as `.git` or `.vscode`), `node_modules`, app data and system folders. Programs keep identical copies there on purpose, and removing one can break them. If you want to search one of these, add it as its own folder.

## Can it remove broken shortcuts?

Yes, on Windows, on the **Shortcuts** screen. You choose which ones, and they go to the Recycle Bin. Tidy only touches shortcuts in your own Desktop, Start Menu and Recent files. It leaves alone anything that runs at startup, is shared by all users, or points to a drive that isn't connected.

## Will it make my computer faster?

Mostly no. It frees disk space. That helps if your disk is nearly full, but removing caches can make things slightly slower until they are rebuilt. Switching off startup programs you don't need can make signing in quicker.

## Why does it find less than other cleaners?

Tidy counts space it can actually free. It does not report "issues", and it does not touch areas that need administrator rights.

## Does it clean the registry or free up memory?

It does not "optimize" memory or stop programs. On Windows, the command-line tool can remove leftover registry entries for programs that are gone, only if you ask. This frees no meaningful space and will not speed anything up.

## Can I undo a cleanup?

- Items sent to the Trash or Recycle Bin can be restored from there.
- Items deleted permanently cannot.
- Startup and registry changes can be undone from History.

## Can I stop it touching a particular folder?

Yes. Add it under **Settings**, in excluded folders.

## Does it collect any data?

No. There is no telemetry and nothing is uploaded. Logs and crash reports stay on your computer.

## Where does Tidy keep its own files?

Settings, the audit log, undo history and crash reports are in one folder. Installing Tidy on another drive does not move it, but you can: open **Settings** and choose **Move to another folder**. Pick a drive that is always connected, because Tidy will not clean anything while the folder is missing.

The default is:

- Windows: `%APPDATA%\Tidy`
- macOS: `~/Library/Application Support/Tidy`
- Linux: `~/.local/share/Tidy`

## Why does my computer warn me when I open the installer?

The installers are not code-signed yet. Download them only from this project's [releases page](https://github.com/scttech/system_cleaner/releases), and compare the checksum with `SHA256SUMS.txt` if you want to be sure.

## It removed something it shouldn't have

Don't empty the Trash. Check there first, then [report it](https://github.com/scttech/system_cleaner/issues/new/choose). The audit log shows exactly what was removed and when.
