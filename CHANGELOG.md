# Changelog

All notable changes to Tidy are listed here. Versions follow [Semantic Versioning](https://semver.org/).

## [0.1.0] - Unreleased

The first public beta.

**This is beta software. Keep backups of anything important.** Read the [FAQ](https://github.com/scttech/system_cleaner/blob/master/docs/FAQ.md) to see what Tidy removes.

### Installing

The installers are not code-signed yet, so your system will warn you.

- **Windows 10 or later:** run the `.exe`. If SmartScreen appears, choose **More info**, then **Run anyway**.
- **macOS 12 or later:** open the `.dmg` and drag Tidy to Applications. Try to open it once, then go to **System Settings**, **Privacy & Security**, and choose **Open Anyway**.
- **Linux (Ubuntu 22.04 or later):** install the `.deb`, or make the `.AppImage` executable and run it.

You can check a download against `SHA256SUMS.txt`.

### Added

- Cleanup of temporary files, browser caches, trash, logs and crash reports. Nothing changes until you review and confirm.
- Developer caches (npm, Yarn, pnpm, pip, Cargo, Gradle, Maven, Go, NuGet, JetBrains, Playwright, Puppeteer), each showing what it costs to rebuild. None are selected for you.
- Disk space view: a treemap of what is taking up room, and the largest files. Read-only.
- Show any duplicate or large file in Explorer or Finder.
- Search and sort on the Review and Duplicates screens.
- A summary of how much space you have freed, month by month.
- The Startup screen shows which program each entry belongs to, with a shortcut to uninstall it through Windows, and warns about programs installed in more than one version (Windows).
- The Startup screen points out entries whose program is gone, and folders that uninstalled programs left behind, which you can move to the Recycle Bin (Windows).
- Privacy cleaner: clear cookies and browsing history for Chrome, Edge, Brave, Chromium and Firefox (cookies only), moved to the Trash.
- Scheduled reports now list problems as well as space to free, and can be sent as HTML or plain text.
- Updates from inside the app: check when you like (or at startup, if you turn that on), and install with one click. Updates are signed.
- Old files finder: large files that have not changed in a long time, moved to the Trash only if you choose them.
- Scheduled scans (daily, weekly or monthly) that never clean by themselves, with an optional email report sent through your own mail account.
- Remove broken shortcuts you choose (Windows); they go to the Recycle Bin. Broken shortcuts shared by all users have a "Show in folder" link, so you can delete them in File Explorer, where Windows asks for administrator permission.
- Preview images and text files when comparing duplicates.
- Duplicate file finder that always keeps at least one copy and moves the rest to the Trash.
- Startup manager that switches programs off and on. On Windows, an entry whose program is gone, or that has no command at all, can also be removed, and put back from History.
- On the Privacy screen, a Chrome, Edge or Brave that is running with no window (so its files stay locked) can be stopped with one click, without losing any open tabs (Windows).
- History with undo for startup and registry changes, and an audit log of every action.
- The duplicate finder skips git project folders (anything holding a `.git` folder), where build output holds copies on purpose; a setting turns this off.
- The Disk space screen explains what is using your space in plain words, with a breakdown of each item and commands to copy, and shows how much of a drive could not be seen (Windows).
- Option to keep Tidy's records on another drive.
- Advanced settings for the duplicate finder, default selections and moving caches to the Trash, with Restore defaults.
- Read-only reports on memory use, stale registry entries and broken shortcuts.
- Desktop app with light and dark themes, and a command-line tool (built from source).
- Opt-in cleanup of stale registry entries on Windows, command line only, backed up and undoable.
- Opt-in system cleanup on Windows and Linux, using the system's own tools with administrator permission.

### Known limitations

- System cleanup is not available on macOS.
- On macOS, Tidy cannot tell whether a file is in use. Close other apps before cleaning.
- The `.deb` package cannot update itself. New versions have to be downloaded by hand.
