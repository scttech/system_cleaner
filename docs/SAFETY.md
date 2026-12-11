# SAFETY

This document defines Tidy's safety model and the legal notice shown to users.

## Safety rules (non-negotiable)

1. **Dry-run first.** Every operation starts as a read-only scan. Nothing is modified until the user reviews and confirms.
2. **Allow-list only.** Only paths under explicitly defined target roots are candidates.
3. **Single choke point.** All deletions go through `safety::authorize`, and the executor only accepts the `AuthorizedPath` type it produces.
4. **Re-check at execution.** Paths are re-validated immediately before acting, not just at scan time. Re-validation includes the target's own rules (age, file-name filter, excluded folders, ownership, links, in-use), so a plan file is only a list of candidates and editing it cannot widen what may be removed.
5. **Protected paths are untouchable.** System directories, drive roots, the home directory root, and user document folders (Documents, Pictures, Desktop, etc.) are never candidates for junk cleanup. Duplicate finding may include them only when the user explicitly selects them as roots.
6. **No symlink or junction escape.** Never follow links out of a target root.
7. **Reversible by default.** Anything that is not pure cache goes to the Trash or Recycle Bin.
8. **Startup entries are disabled, not deleted,** except for dead ones (rule 27). Tidy does not uninstall programs either: it can show which installed program an entry belongs to and open the system's uninstall screen, where you decide. Folders an uninstaller left behind are covered by rule 24.
9. **Duplicates:** never auto-select; always keep at least one copy per group (enforced in core).
10. **Skip, don't force.** In-use or locked files are skipped and reported.
13. **Dry-run is the default.** `tidy clean` changes nothing unless `--yes` is given.
14. **Say what it costs.** Categories that are slow to rebuild (developer caches, IDE indexes, downloaded browsers) show their rebuild cost and are never pre-selected.
15. **Report, don't "fix", what is not ours.** By default Tidy only reads the registry and process list (`insights`). The registry is changed only by the opt-in `tidy registry clean` (rule 18) and the startup toggle (rule 17); processes are never touched, except the one case in rule 28. Broken shortcuts are listed, and removed only on request (rule 20).
17. **Switching a startup entry is not removing it.** Disabling writes only the per-user `StartupApproved` flag for an entry (what Task Manager does). Machine-wide entries are read-only, ids cannot name paths outside the startup folders, and every change is audited and reversible.
18. **Registry cleanup is opt-in, narrow, backed up and undoable.** Only with `tidy registry clean --yes` (and a typed confirmation in a terminal). Only a single entry directly under the current user's `Uninstall` or `App Paths` key, and only if its target no longer exists; never HKLM, Run keys or anything else. The key is backed up (`.json` and a `.reg` file) and the change journaled before it is deleted; if the backup fails nothing is removed. `tidy undo` restores a key only if it does not exist now, so it never overwrites something that has changed since.
20. **Broken shortcuts are removed only when asked.** Nothing is pre-selected. Only `.lnk` files in your own Desktop, Start Menu and Recent folders, never the Startup folder or all-users locations. Each is re-checked as still broken (a target on an unplugged or network drive does not count) and moved to the Recycle Bin. This is the one cleanup that may act on your Desktop. For all-users shortcuts Tidy only offers "show in folder" (it opens File Explorer with the file selected); the user deletes it there and Windows handles the administrator prompt. Tidy does not elevate and does not delete these itself.
22. **Old files are only suggestions.** The old files finder searches only folders you choose, skips what the duplicate finder skips, and pre-selects nothing. A file counts as old only if it was neither modified nor created within the chosen time. Chosen files are re-checked as unchanged and moved to the Trash, never deleted.
23. **Updates are asked for, and signed.** Tidy checks for a new version only when told to (checking at startup is off by default) and installs only on a click, never during a cleanup. A download not signed with the project's key is rejected.
24. **Leftover folders are removed only when asked.** Only a folder directly in your local app data that its uninstaller marked as removed, with no program anywhere inside and nothing installed claiming it. This is re-checked at the moment of removal, and the folder is moved to the Recycle Bin, never deleted. Settings and data folders are never touched.
25. **Cookies and history only when asked.** Nothing is pre-selected, and neither is part of a scan or a scheduled run. Only a fixed list of files in each browser profile can be chosen; saved passwords, bookmarks, autofill and extensions are not on it, and the files are never opened. A browser that is running is skipped, never closed (see rule 28 for one that has no window). Files are moved to the Trash, never deleted.
26. **System cleanup uses the system's own tools, only when asked.** Off until turned on in Settings. Tidy asks the operating system to run one tool from a fixed list as administrator, after a warning, one at a time, with the system's own permission prompt. It takes no custom paths or commands, deletes no system file itself, and never does this from a scheduled scan. These removals cannot be undone. Each run is recorded in the audit log. [Why not our own elevated helper](ARCHITECTURE.md#system-cleanup).
27. **A dead startup entry can be removed when asked (Windows).** Only your own (a value in your `Run` key, or a shortcut in your Startup folder), and only if the program it runs definitely no longer exists; a drive that is not plugged in does not count. This is re-checked at the moment of removal. The entry is saved in the change journal first, and if that fails nothing is removed. A shortcut also goes to the Recycle Bin. Undo recreates the entry only if nothing by that name exists now.

28. **A browser with no window can be stopped when asked (Windows).** Chrome, Edge and Brave can keep a process alive after their last window closes, which locks the cookie and history files. On the Privacy screen, and only after a confirmation, Tidy can end that browser, but only if none of its processes owns a visible window, so no open tab or unsaved page is lost. This is checked again at the moment of stopping. The UI sends only the browser name; Tidy finds the processes itself. Firefox and Chromium are never stopped (Chromium and Chrome share a process name on Linux), nothing else is ever stopped, and every stop is written to the audit log.21. **Scheduled scans only look.** A scheduled run never removes anything; there is no setting that makes it. Email reports are off by default, contain category totals and a list of problems found (naming programs, never files or folders), go only through the mail server you entered, and the password stays in the system keychain. The connection is encrypted unless you choose "None", which Tidy warns you about; "Auto" never falls back to unencrypted.
19. **Undo is conservative.** `tidy undo` acts only if the item is still exactly as Tidy left it; otherwise it reports the difference and leaves it alone.
16. **Duplicates: you choose, and one copy always stays.** Tidy never picks duplicates to remove on its own. Before a copy goes to the Trash (never permanent deletion) the executor re-checks that a kept copy still exists with identical content and that the copy is still identical to it; hard links, changed files and files outside the searched folders are left alone.
11. **Audit log** of every action, viewable by the user.
12. **User-level by default.** Tidy never runs as administrator or root. The one exception is rule 26.
    Advanced settings can change preferences or make Tidy more cautious, never less: a Review category cannot be pre-selected, a Trash category cannot be made permanent, and the protections above cannot be turned off.
    Crash reports stay on this computer (`crash.json` in Tidy's data folder) and are never sent.

## Risk levels shown in the UI

| Level | Meaning | Default |
|---|---|---|
| Safe | Regenerable cache/temp data | Pre-selected |
| Review | Likely fine, but the user may want to look (e.g. old logs, Downloads installers) | Not pre-selected |
| Advanced | Could affect behavior (e.g. system-level caches) | Hidden unless enabled in Settings |

## First-run disclaimer (shown before first use; acceptance required)

> **Important: please read.**
>
> This software is provided **"AS IS"**, without warranty of any kind, express or implied, including but not limited to warranties of merchantability, fitness for a particular purpose, and non-infringement. **There is no guarantee** that it will be error-free or that it will not remove files you wanted to keep.
>
> **You use this software entirely at your own risk.** The authors and contributors are not liable for any loss of data, system instability, or other damages arising from its use.
>
> Tidy is designed to be cautious. It previews changes before making them and, where possible, sends items to your Trash or Recycle Bin. Some items, such as caches and temporary files, are deleted permanently. Still, you are responsible for reviewing what it proposes and for keeping backups of anything important.
>
> [ ] I have read and understand this notice and agree to use Tidy at my own risk.
>
> [ Continue ]  [ Quit ]

**Implementation notes**
- Store `{accepted: true, version: "<disclaimer-version>", timestamp}` locally; re-prompt if the disclaimer text version changes.
- The Continue button stays disabled until the checkbox is ticked.
- Repeat the short form in About and in the README.
- Have the final text reviewed by a lawyer before a public release. This is a draft, not legal advice.

## Short form (README, About, footer)

> Provided "AS IS" with no warranty or guarantee. Use at your own risk. Review all changes before cleaning and keep backups of important data.

## Reporting a problem
See [SECURITY.md](../SECURITY.md) and the issue templates: how to report bugs, unintended deletion, and vulnerabilities.