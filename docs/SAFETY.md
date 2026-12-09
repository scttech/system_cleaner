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
8. **Never delete startup entries.** Disable and enable only.
9. **Duplicates:** never auto-select; always keep at least one copy per group (enforced in core).
10. **Skip, don't force.** In-use or locked files are skipped and reported.
13. **Dry-run is the default.** `tidy clean` changes nothing unless `--yes` is given.
14. **Say what it costs.** Categories that are slow to rebuild (developer caches, IDE indexes, downloaded browsers) show their rebuild cost and are never pre-selected.
15. **Report, don't "fix", what is not ours.** Tidy only reads the registry and process list (`insights`); it never modifies them. The same goes for shortcuts: broken ones are listed, never deleted.
17. **Startup entries are switched, never removed.** The only registry write Tidy makes is the per-user `StartupApproved` flag for an entry (what Task Manager does). Machine-wide entries are read-only, ids cannot name paths outside the startup folders, and every change is audited and reversible.
16. **Duplicates: you choose, and one copy always stays.** Tidy never picks duplicates to remove on its own. Before a copy goes to the Trash (never permanent deletion) the executor re-checks that a kept copy still exists with identical content and that the copy is still identical to it; hard links, changed files and files outside the searched folders are left alone.
11. **Audit log** of every action, viewable by the user.
12. **User-level only.** No admin/root operations in v1.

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
> Tidy is designed to be cautious. It previews changes before making them and sends most items to your Trash or Recycle Bin. Still, you are responsible for reviewing what it proposes and for keeping backups of anything important.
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
Add a `SECURITY.md` / issue template before public release: how to report bugs and how to report a safety-related issue (e.g. unintended deletion).
