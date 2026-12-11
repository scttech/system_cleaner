# ARCHITECTURE

## Overview

```
┌──────────────────────────────────────┐
│ Frontend (Svelte + TS, in webview)   │
└───────────────┬──────────────────────┘
                │ Tauri IPC: commands (request/response) + events (progress)
┌───────────────▼──────────────────────┐
│ app/src-tauri  (thin adapter)        │  no business logic
└───────────────┬──────────────────────┘
                │ plain Rust calls
┌───────────────▼──────────────────────┐
│ crates/tidy-core                     │  all logic; UI-agnostic; testable
│  ├─ safety     (path policy)         │
│  ├─ targets    (what to look for)    │
│  ├─ scan       (read-only walk)      │
│  ├─ clean      (the executor)        │
│  ├─ inuse      (open-file detection) │
│  ├─ insights   (read-only reports)   │
│  ├─ dupes      (find + resolve)      │
│  ├─ startup    (per-OS backends)     │
│  ├─ plan       (data model)          │
│  ├─ audit      (JSONL log)           │
│  └─ platform   (cfg-gated per OS)    │
└──────────────────────────────────────┘
        ▲
        │ same API
┌───────┴──────────┐
│ crates/tidy-cli  │  dev/test harness and power-user tool
└──────────────────┘
```

`crates/tidy-notify` sits between the core and both front ends: it runs a scheduled scan and sends the email report. Apart from the app's update check, it is the only thing that uses the network.

**Rule:** `tidy-core` must never depend on Tauri or any UI crate.

## Core data flow

```
Scan  ->  ScanResult  ->  (user review/selection)  ->  CleanPlan  ->  Execute  ->  CleanReport
```

- `ScanResult`: categories, each with items (path, bytes, mtime, risk). Read-only; produced without side effects.
- `CleanPlan`: the subset the user approved. Serializable to JSON.
- `Execute`: re-validates every path via `safety` at execution time, then deletes or trashes, then writes the audit log.
- `CleanReport`: freed bytes, per-item outcomes (done / skipped-in-use / refused-by-safety / error).

## Module notes

### safety
- Single choke point: `fn authorize(path, intent) -> Result<AuthorizedPath, Refusal>`.
- The executor only accepts `AuthorizedPath`, a type that can only be constructed by `authorize`. This makes it a compile-time guarantee that nothing is deleted without a safety check.
- Checks, in order: absolute path with no `..` (checked on the text, since Windows verbatim paths treat `..` as a name); not a symlink, junction or reparse point (links are refused, never followed); canonical path strictly inside an allow-listed root (the root itself is refused); not inside a protected tree, not a protected directory, and not an ancestor of one; not a mount point or drive root.
- `Policy` holds the protected paths. *Tree* entries protect a directory and everything under it; *exact* entries (home, `/home`) protect only that directory. Defaults are per-OS constants in `platform/` plus the user's Documents/Pictures/Desktop/Videos/Music folders and credential directories (`.ssh`, `.gnupg`, `.aws`). User exclusions are added as trees.
- A root is rejected (`BadRoot`) if it is itself protected or is a filesystem root. A root that merely contains a protected subtree is allowed, and that subtree stays protected.
- Comparisons use `platform::compare_key` (strips `\\?\`, folds case on Windows and macOS).
- `authorize` returns the resolved canonical path; the executor must act on that, not on the caller's input.

### junk
- Targets (`targets/`) are declarative: id, label, description, risk (`Safe | Review | Advanced`), root paths, optional glob filter (file names, case-insensitive), minimum file age, excluded directories (owned by another target, so nothing is double-counted), an owner-only flag for shared directories like `/tmp`, a needs-elevation flag, and delete mode (`PermanentCache | Trash`). The built-in lists live in `platform/<os>.rs` and are built from a `Locations` value (home, cache, temp, ...), so tests can use fake directories.
- The scanner (`scan/`) uses a parallel walk (`std::fs::read_dir` + `rayon`; a custom walk rather than `ignore`/`walkdir` because it needs a bottom-up rollup), tolerant of permission errors and files vanishing mid-scan. It never follows links.
- **All-or-nothing rollup:** a directory is reported as one item only if *everything* inside qualifies (old enough, matching the filter, readable, no links, no excluded subfolders, regular files only). Otherwise its qualifying children are reported individually. So a plan can never delete a file the scanner judged ineligible. The root itself is never an item, and folders with no files are not reported.
- **Honest numbers:** roots are validated with `safety::check_root` before any walk, and every item is re-checked with `safety::authorize` before it is reported. Refused items are left out of the totals and counted in `refused_items`. Entries that were unreadable, links, or special files are counted in `skipped_entries`. Paths that are not valid Unicode cannot round-trip through a JSON plan, so they are left out and counted as skipped. Targets that were not walked (needs elevation, Advanced disabled, root refused) are listed in `skipped_targets` with a reason. Sizes are logical file sizes, not allocated disk blocks.
- Targets that need elevation (Windows Update downloads, Delivery Optimization) are defined but never scanned in v1.
- **Minimum age is configurable** through `AgePolicy` (serializable, so the GUI can persist it): a per-target override, else a global override, else the target's own default. `0` means no minimum. CLI: `--min-age 12h`, `--min-age-for win.temp=0`; `tidy targets` lists ids and defaults.
- **Recently changed directories** (the folder's own modified time is within the minimum age) are never reported as a whole, even if every file inside is old; the old files inside are reported individually.
- **In-use detection** (`inuse` module, on by default, `--no-in-use-check` to disable): Windows tries an exclusive-share open and treats a sharing violation as in use; Linux scans `/proc/*/fd` (your own processes only); macOS reports `Unknown` for now. In-use files are not offered, and their count and bytes are reported (`in_use_files`, `in_use_bytes`). `Unknown` is not treated as safe: the executor (Phase 3) must still re-check and skip whatever the OS refuses to delete.
- **Paths that are not valid Unicode** round-trip exactly: a normal path is a JSON string, otherwise `{"raw": [code units]}` (UTF-16 units on Windows, bytes on Unix; valid only on the OS family that produced it). The audit log keeps a lossy `path` for reading plus an exact `path_raw`.
- Progress reported via a callback or channel (`ProgressSink` trait) so CLI and Tauri can both consume it.
- Cancellation via an `AtomicBool` / cancellation token checked in loops.

### clean (executor)
The only code that removes anything. Per planned item, in order: known target that does not need elevation; `safety::authorize` against the target's *validated* roots; re-validation against the target's current rules (`scan::check_item`: age, filter, excludes, owner, links, readability, in-use); only then the `Disposer`, which accepts nothing but an `AuthorizedPath`. `OsDisposer` deletes (read-only files on Windows are made writable first) or uses the OS Trash. Dry-run is the default (`ExecOptions::default()`), and a dry run writes nothing, not even the audit folder. Every outcome of a real run is audited, and if the audit log cannot be written the run stops. Outcomes: `Done`, `WouldClean`, `SkippedInUse` (also used when the OS reports a lock), `Gone`, `NoLongerEligible`, `RefusedBySafety`, `Error`. After a failed directory removal, `freed` reports only what actually went. Execution must use the same age settings as the scan, or items may no longer qualify (the plan deliberately does not carry them). Tests use a `Recorder` disposer, so none touch the real Trash.

### insights (read-only)
`insights::memory` (via `sysinfo`) turns a snapshot into memory pressure plus the top programs grouped by name, with a plain verdict. `insights::registry` (Windows, via `winreg`, `KEY_READ` only) lists Uninstall, App Paths and Run/RunOnce entries that point to an absolute path the OS says is *not found* (permission-denied is never "missing"), with a size estimate. Bare command names and MSI uninstall strings are not judged. `insights::shortcuts` parses `.lnk` files (pure parser, Desktop/Start Menu/Recent) and lists those whose plain local target is *not found*; anything it cannot read reliably is "not judged". These report only. The one follow-up for shortcuts is `shortcut_clean.rs`: the person picks, and each pick passes `safety::authorize` (their own shortcut folders as roots, Startup excluded), is re-checked as broken, and goes to the Trash. Processes are never stopped.

### Impact
Each `Target` may carry an `Impact` (`RebuildCost` none/low/moderate/high plus a note). Default notes for built-in targets live in `targets/impact.rs`; developer caches carry their own. Anything with a Moderate or higher rebuild cost must not be `Safe` (enforced by a test), so it is never pre-selected.

### dupes
`dupes::find` is read-only. Pipeline: walk the roots (links never followed; protected folders, every folder starting with a dot, every folder that holds a `.git` folder, and a default list of cache/system folder names are skipped below a root; a skipped folder is still searched if chosen as a root), group by size, collapse hard links (`same_file::Handle`; they share storage so are not duplicates), hash the first and last 4 KiB with BLAKE3 and regroup, then full BLAKE3 on the survivors. Only equal full hashes are reported, so a group is always byte-identical. Parallel (rayon), cancellable, progress phases `dupes:size|partial|full`. Uses `Policy::for_selected_roots()`: the system and credential protections apply, but the user's own folders are searchable because the user chose them.

Resolution (`dupes::resolve`) never picks files by itself: `plan_from_selection` takes an explicit list, `plan_from_suggestion` applies a `KeepStrategy` only when called. `DupePlan::validate` enforces at least one kept and one removed copy per group, no overlaps or repeats. `DupeExecutor` (dry run by default, Trash only, audited like `clean`) trusts nothing in the plan: a kept copy must still exist with the same size and full hash, otherwise every removal in the group is blocked; each removal must authorize inside the searched roots, still match size and hash, not be a hard link to a kept copy, and not be in use.

### startup (trait per OS)
```rust
trait StartupBackend {
    fn list(&self) -> Result<Vec<StartupEntry>>;
    fn set_enabled(&self, id: &EntryId, enabled: bool) -> Result<()>;
}
```
- Windows: `Run` keys and Startup folders are read; disabling writes only HKCU `StartupApproved` (12-byte value, `0x02` enabled / `0x03` disabled + FILETIME). HKLM and common-folder entries are read-only. Format helpers are pure and unit tested; a real-registry test is `#[ignore]`d and uses a throwaway HKCU key.
- Removal (`startup::remove`, Windows only) is a separate trait, `RemovableStartup`, so `StartupBackend` still cannot delete. It applies only to current-user entries whose program is gone. The `Run` value (or shortcut bytes) is stored in the change journal before anything is touched, and `undo` recreates it only if the name is free.
- macOS: user LaunchAgents; disable is a no-clobber rename to `.plist.disabled`.
- Linux: XDG `.desktop` files (`Hidden=true`); system entries get a user override.
- `startup::apply` looks the entry up, refuses read-only or unknown ids, skips no-ops, and audits every outcome (`Enable`/`Disable` actions).
- No `delete` method exists on the trait, by design.

### audit
- Append-only JSONL at the OS app-data dir: `{ts, action, path, bytes, mode, outcome, error?}`.
- Exposed in the UI via "View log".

## Platform handling
- Use `#[cfg(target_os = "...")]` modules under `platform/`; shared logic stays OS-agnostic.
- Use the `dirs` crate for well-known locations; avoid hardcoding user paths.
- Windows: handle long paths, junctions and reparse points, and files locked by other processes.
- Test with fixtures in temp dirs. **Never run destructive tests against real user directories.**

## Tauri IPC
`app/src-tauri` is a thin adapter (no business logic) and its own Cargo workspace, so core and CLI work never needs the WebView toolchain. State kept in the adapter: the last `ScanResult`, `DupeResult` and `CleanReport`, plus the cancel tokens of running operations.

Request/response commands: `app_info`, `get_disclaimer`, `accept_disclaimer`, `get_settings`, `save_settings` (never overwrites the disclaimer record), `list_targets`, `get_scan`, `plan_summary`, `get_report`, `get_dupes`, `suggest_dupes`, `list_startup`, `set_startup`, `history`, `undo_change`, `get_insights`, `cancel`.

Long operations return an operation id immediately and run on a worker thread: `start_scan`, `start_clean(selection, dry_run)`, `start_find_dupes`, `start_remove_dupes(selection, dry_run)`. Events: `progress { op_id, phase, files_seen, bytes, current_path }` (throttled to about 20/s) and `finished { op_id, ok, cancelled, error }`. The frontend attaches its listeners before starting an operation so a fast one cannot finish unseen.

**The UI never sends paths.** Selections are `{ target_id, indices }` into the stored scan, or `{ group, files }` into the stored duplicate result; out-of-range, repeated and user-excluded items are dropped, and the result still passes through the same executors (`Executor`, `DupeExecutor`) and `safety::authorize` as the CLI. Settings, the disclaimer text and its acceptance record, and undo live in `tidy-core` (`settings`, `undo`) so the CLI and GUI share them.

Frontend (`app/src`, Svelte 5 + TypeScript): `lib/api.ts` is the only file that calls the backend; `lib/store.svelte.ts` holds state and ticks; components only render.

## Error handling and logging
- `thiserror` for library errors; `anyhow` only in binaries.
- `tracing` for logs; file appender in the app-data dir. Do not log file contents.
- Crashes (`crash.rs`): the app installs a panic hook that writes `crash.json` to the app-data dir, and the next launch shows it. Dismissing renames it to `crash-previous.json`. A panic in a background operation is caught so the UI still gets its `finished` event.

## Data folder
`datadir.rs` decides where settings, the audit log, the undo journal, registry backups and crash reports live: `<app data>/Tidy` unless moved, in which case `location.json` there points elsewhere. Moving copies (never deletes), renames anything already at the destination aside, repoints registry backup paths, and writes the pointer last. Protected locations and folders Tidy cleans are refused. If the chosen folder is missing, `AuditLog::open_default` fails, so no action can run, and the app offers to go back to the default.

## Disk usage
`usage.rs` walks a root in parallel, never following links or crossing mount points, and keeps every folder but only the 50 largest files in each (the rest are summed). The app holds the tree and the UI asks for one folder at a time by node id. It is strictly read-only; the treemap layout is the only logic in the frontend (`treemap.ts`).

"Show in Explorer/Finder" takes a node id or a duplicate group and file index, never a path, and only reveals the item (`tauri-plugin-opener`, called from Rust).

`preview.rs` shows the start of a text file or an image (up to 15 MB), judged by content rather than name. The app asks by duplicate group index, and contents are never logged. SVG is shown as text, not rendered.

## Cleanup summary
`summary.rs` totals completed removals from the audit log by month, keeping permanent deletions (space freed) apart from moves to the Trash.

## Advanced settings
`advanced.rs` holds the rules a person may change (duplicate skips, which Safe categories start ticked, Trash instead of permanent delete, size of the largest-files list) and applies them to targets and duplicate options. They are used by the app; the CLI has its own flags. Changing a delete mode discards the stored scan.

## Old files
`oldfiles.rs` reuses the duplicate finder's walker and root checks, keeps files whose later of modification and creation time is older than the limit (access times are too unreliable to use), and removes only paths present in the search result, through `safety::authorize`, to the Trash.

## Scheduled scans
The operating system's scheduler starts the app with `--scheduled-scan`, which scans without opening a window and exits (`tidy scheduled-scan` does the same from the CLI). `schedule.rs` in the core holds the settings, the report text and the registration: a Task Scheduler task on Windows, a LaunchAgent on macOS, a systemd user timer on Linux (Linux without systemd is not supported). All are per-user, with no elevation. Turning the schedule off deletes the Windows task, and unloads the agent or disables the timer elsewhere.

The scan also runs the read-only problem checks (`issues`). The result is saved to `last-scan.json` (category totals and program names, no file names) for the Dashboard. `tidy-notify` emails it if enabled and at least the chosen size was found: SMTP over TLS or required STARTTLS (`lettre`, using the system TLS library). "Auto" means TLS on port 465 and required STARTTLS otherwise. Unencrypted SMTP is used only if the person chooses "None", and may then be used without a sign-in. The password is stored with `keyring` (Credential Manager, Keychain, Secret Service) under the user name, server and port, so it is never sent to a server it was not saved for.

## Updates
`app/src-tauri/src/update.rs` wraps `tauri-plugin-updater`. It reads `latest.json` from the latest GitHub release, only when the person asks or has enabled `check_updates` (off by default). The plugin verifies each download against the public key in `tauri.conf.json` and does not allow downgrades. Installing is refused while an operation is running. A build with no key, and a Linux package install (which would need root), point to the download page instead. The installers workflow signs update files when the key secrets are set, and `scripts/latest-json.py` writes the manifest.

## Packaging
`.github/workflows/installers.yml` builds a per-user NSIS installer (Windows), a universal DMG (macOS) and deb/AppImage (Linux, on Ubuntu 22.04). It runs by hand (artifacts only) or on a `v*` tag, which also creates a draft release with checksums and the matching CHANGELOG section as notes; the tag must match the app version. A person publishes the draft. Nothing is code-signed yet. Test them with [QA.md](QA.md).

## System cleanup

Some space can only be freed with administrator rights. For this, Tidy asks the operating system to run **one of its own tools** elevated (`system_clean`). Tidy itself never runs elevated, ships no program that does, and deletes no system file itself.

| System | Tasks | Elevation |
|---|---|---|
| Windows | `Dism /Online /Cleanup-Image /StartComponentCleanup`; Disk Cleanup (`cleanmgr`), where the person picks what to remove | UAC |
| Linux | `apt-get clean`, `dnf clean packages`, `journalctl --vacuum-time=4weeks` | `pkexec` (polkit) |
| macOS | none: the system protects most of this and there is little to gain | |

### Why the system's tools and not our own elevated helper

Decided December 2026.

- **Our helper could be swapped out.** Tidy installs into the user's own folder, so anything running as that user can overwrite its files. A replaced helper would receive administrator rights the next time the person approved the prompt.
- **Nobody could tell.** Tidy is not code-signed, so the prompt would say "Unknown publisher" for our helper and for an impostor alike. For a Windows tool it names Microsoft, which the person can check.
- **Deleting system files is easy to get wrong.** An elevated process walking folders that ordinary users can write to (such as `C:\Windows\Temp`) can be tricked through links into deleting something else. The system's tools already handle this, and know which files are still needed.

What we give up: Tidy usually cannot show sizes or a file list beforehand, nothing goes to the Trash, and Disk Cleanup has its own window.

Revisit only if releases become code-signed **and** a helper can be installed where users cannot write (such as Program Files).

### How it is kept narrow

- A closed list. Callers pass a task id; there is no way to supply a program, path or argument.
- Programs are named by absolute path. On Windows the Windows folder is read from `HKLM`, not from `%SystemRoot%`, which any process running as the user can change.
- The audit log is written before the tool starts; if that fails, nothing runs.
- The app offers it only when `system_cleanup` is turned on (off by default). Scheduled scans never use it.

## Testing strategy
A disposable Linux container (`docker/Dockerfile`, `scripts/e2e-linux.sh`) runs the full suite as a normal user and then a real clean against a synthetic home, including a tampered plan that must be refused. The script refuses to run outside a container.

- Unit: safety rules (heavy emphasis), target definitions, hashing pipeline.
- Integration: temp-dir fixtures through the full scan, plan, execute flow.
- Property tests (`proptest`) for path authorization edge cases.
- CI matrix: ubuntu, macos, windows.
- Manual: real-machine dry runs per release.

## Security and privacy
- No network access except the optional update check and the email report, which is off until the user sets it up. `tidy-core` has no network code.
- The mail password is kept only in the OS keychain, never in a Tidy file or log.
- No telemetry by default.
- Least privilege: user-level only in v1. If elevated cleaning is added later, it lives in a separate, minimal, audited helper.
