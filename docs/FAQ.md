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

Windows Update downloads and the Delivery Optimization cache need administrator rights, so Tidy does not clean them itself. They are only shown if you turn on Advanced categories. [System cleanup](#can-it-clean-up-system-files) can remove them with Windows' own tool.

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

Folders whose name starts with a dot (such as `.git` or `.vscode`), `node_modules`, app data and system folders. Also any folder that contains a `.git` folder, because projects keep build output and libraries there (a Maven `target` folder holds the same jar in every project). You can turn this off under Advanced settings, and a folder you choose yourself is always searched. Programs keep identical copies there on purpose, and removing one can break them. If you want to search one of these, add it as its own folder.

## Can it remove broken shortcuts?

Yes, on Windows, on the **Shortcuts** screen. You choose which ones, and they go to the Recycle Bin. Tidy only touches shortcuts in your own Desktop, Start Menu and Recent files. It leaves alone anything that runs at startup, is shared by all users, or points to a drive that isn't connected.

For a broken shortcut shared by all users (in the all-users Start Menu or Desktop), Tidy can't delete it, because that takes administrator rights and Tidy never runs as administrator. Instead, the screen has a **Show in folder** link that opens File Explorer with that shortcut selected. Delete it there, and Windows asks for your permission itself.

## Will it make my computer faster?

Mostly no. It frees disk space. That helps if your disk is nearly full, but removing caches can make things slightly slower until they are rebuilt. Switching off startup programs you don't need can make signing in quicker.

## Why does it find less than other cleaners?

Tidy counts space it can actually free. It does not report "issues", and it leaves areas that need administrator rights alone unless you turn on [system cleanup](#can-it-clean-up-system-files).

## Does it clean the registry or free up memory?

It does not "optimize" memory or stop programs. On Windows, the command-line tool can remove leftover registry entries for programs that are gone, only if you ask. This frees no meaningful space and will not speed anything up.

## Can I undo a cleanup?

- Items sent to the Trash or Recycle Bin can be restored from there.
- Items deleted permanently cannot.
- Startup and registry changes can be undone from History.

## Can I stop it touching a particular folder?

Yes. Add it under **Settings**, in excluded folders.

## Can it find files I have forgotten about?

Yes. **Old files** lists large files in folders you choose that have not been modified in six months to five years. It cannot tell whether you still open them, so nothing is ticked for you. Anything you remove goes to the Recycle Bin or Trash, where the space is freed once you empty it.

## Can it scan automatically?

Yes. In **Settings**, under **Scheduled scans**, choose daily, weekly or monthly and a time. Your system's own scheduler runs the scan, so Tidy does not need to be open, but the computer must be on and you must be signed in. On Windows laptops, the scan may not run while on battery. A scheduled scan never cleans anything.

Turn the schedule off before uninstalling Tidy, so no scheduled task is left behind.

## Can it email me the results?

Yes, if you give it a mail account to send with. Turn on **Email me what each scheduled scan finds**, enter your provider's outgoing (SMTP) server, user name and password, and press **Send test email**. The email lists how much each category could free, and any problems found: startup entries and folders left by programs that are gone, programs installed in more than one version, broken shortcuts and stale registry entries (the last four mostly apply to Windows). It names programs, never files. Choose **Plain text** or **HTML** under **Format**. You get an email when there is at least as much to clean as you chose, or when there is a problem to report.

| Provider | Server | Encryption and port |
|---|---|---|
| Gmail | `smtp.gmail.com` | SSL/TLS, 465 |
| iCloud | `smtp.mail.me.com` | STARTTLS, 587 |
| Yahoo | `smtp.mail.yahoo.com` | SSL/TLS, 465 |

The encryption choices are **SSL/TLS**, **STARTTLS**, **Auto** (SSL/TLS on port 465, otherwise STARTTLS) and **None**. None is for a mail server on your own network that does not support encryption; your password and the report can be read by others on the way, and the user name can be left empty if the server does not ask you to sign in.

Most providers need an **app password**, created in your account's security settings, instead of your normal password. Some, including many Outlook.com and work accounts, no longer allow signing in with a password at all; Tidy cannot send through those.

## Can it clear my browsing history and cookies?

Yes, on the **Privacy** screen (or with `tidy privacy list` and `tidy privacy clear`). It covers Chrome, Edge, Brave, Chromium and Firefox. Nothing is selected until you tick it, and it is never part of a scan or a scheduled run.

- **Close the browser first.** Tidy will not close a browser that has windows open. Chrome and Edge on Windows can keep running with no window after you close them. When that is the case, the Privacy screen offers **Stop Microsoft Edge** (or Chrome, or Brave). Nothing is lost, because there is no window, and the browser starts again the next time you open it.
- **Clearing cookies signs you out** of websites in that browser.
- **Clearing history** also clears the downloads list and address bar suggestions, but not downloaded files.
- **Firefox history is not offered**, because Firefox keeps it in the same file as your bookmarks. Use Firefox's own History menu.
- What is cleared goes to the Recycle Bin or Trash. Empty it to remove it for good. If your browser syncs to an account, it may bring the data back.

Saved passwords, bookmarks, autofill and extensions are never touched.

## I uninstalled a program, but some of it is still there

Uninstallers do not always remove everything. On Windows, the **Startup** screen (and `tidy startup list`) points out:

- **Startup entries whose program is gone.** You can turn them off.
- **Folders left behind.** You can look inside each one, and move it to the Recycle Bin if you choose (`tidy leftovers clean` previews this; add `--yes` to do it). If the program also kept settings or data somewhere, that folder is named too. Tidy never removes it, because it may hold work you want.

Folders are only listed when the uninstaller left a clear marker saying the program was removed, which apps installed with Squirrel (Slack, Postman and many others) do. Tidy does not guess from folder names, so other leftovers will not appear.

## Can it remove a startup entry?

Only one that points at a program which no longer exists, on Windows. The **Startup** screen shows **Remove…** next to it. A backup is saved, so you can undo it from **History**.

Entries for programs that are still there can be turned off, but not removed. Entries that apply to all users are left alone, because changing them needs administrator rights.

## Can it uninstall a program I do not use?

Not itself. On Windows, the **Startup** screen shows which installed program each entry belongs to, with an **Uninstall…** link that opens Windows' own list of installed apps. A program's uninstaller knows how to remove it properly.

The same screen warns you if a program is installed in more than one version, which often means an old one was left behind. Things that are meant to sit side by side, such as Python, Java and Microsoft runtimes, are not flagged.

## My disk is full. What is using it?

Open **Disk space** and measure your drive (for example `C:\\`), or run `tidy usage C:\\`. Under **What is using your space**, Tidy names the big items in plain words and says what can safely be done about each. It lists what is inside each one and, for some (Docker, npm, pip, Playwright, the hibernation file), commands you can copy and run yourself; Tidy never runs them. For Docker they include the steps to shrink its disk file, which does not get smaller by itself. It also shows how much of the used space it could not see, such as restore points and protected system folders. This only reads; it never needs administrator rights and never deletes anything.

## Can it clean up system files?

Yes, on Windows and Linux, if you turn it on: **Settings**, **Advanced settings**, **Show cleanups that need administrator rights**. A **System cleanup** screen appears.

- **Windows:** remove old Windows Update files, or open Windows' Disk Cleanup to remove things like a previous Windows installation.
- **Linux:** clear the downloaded package cache, or remove system logs older than four weeks.

Tidy does not delete these files itself. It asks your system to run its own tool, and your system asks you for permission. On Windows, that prompt should show **Microsoft Windows** as the publisher; if it does not, choose **No**.

What these remove cannot be recovered, and Tidy usually cannot tell you in advance how much space you will get back.

## How do I update it?

Open **About** and press **Check for updates**. If there is a new version, you can read what changed and press **Install and restart**. Tidy can also check each time it starts; that is off unless you turn it on, and it never installs anything without asking. If you installed the Linux `.deb`, download the new one from the releases page.

## Does it collect any data?

No. There is no telemetry, and nothing is sent to us or anyone else. Logs and crash reports stay on your computer. Tidy uses the internet for two things only: checking GitHub for a new version when you ask (or at startup, if you turn that on), and sending the email report, if you set one up, through your own mail account.

## Where does Tidy keep its own files?

Settings, the audit log, undo history, crash reports and the last scheduled scan are in one folder. A mail password, if you saved one, is in your system's keychain instead. Installing Tidy on another drive does not move it, but you can: open **Settings** and choose **Move to another folder**. Pick a drive that is always connected, because Tidy will not clean anything while the folder is missing.

The default is:

- Windows: `%APPDATA%\Tidy`
- macOS: `~/Library/Application Support/Tidy`
- Linux: `~/.local/share/Tidy`

## Why does my computer warn me when I open the installer?

The installers are not code-signed yet. Download them only from this project's [releases page](https://github.com/scttech/system_cleaner/releases), and compare the checksum with `SHA256SUMS.txt` if you want to be sure.

## It removed something it shouldn't have

Don't empty the Trash. Check there first, then [report it](https://github.com/scttech/system_cleaner/issues/new/choose). The audit log shows exactly what was removed and when.
