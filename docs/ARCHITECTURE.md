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
│  ├─ junk       (targets, scan, clean)│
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
- Targets are declarative: id, label, description, risk (`Safe | Review | Advanced`), per-OS root paths, optional glob filters, minimum file age, and delete mode (`PermanentCache | Trash`).
- Scanner uses a parallel walk (`ignore` / `walkdir` + `rayon`), tolerant of permission errors and files vanishing mid-scan.
- Progress reported via a callback or channel (`ProgressSink` trait) so CLI and Tauri can both consume it.
- Cancellation via an `AtomicBool` / cancellation token checked in loops.

### dupes
1. Walk the roots and group by file size, dropping singletons.
2. Hash the first and last N KB (e.g. 4 KB each) and regroup.
3. Full BLAKE3 hash on the survivors and regroup.
- Skip hardlinks to the same file (device and inode, or file ID on Windows).
- Resolution: user chooses what to remove, with at least one kept per group enforced in core, not just the UI. Removal goes to Trash.

### startup (trait per OS)
```rust
trait StartupBackend {
    fn list(&self) -> Result<Vec<StartupEntry>>;
    fn set_enabled(&self, id: &EntryId, enabled: bool) -> Result<()>;
}
```
- Windows: registry (`windows` / `winreg`), Startup folder, StartupApproved keys; HKLM is read-only without elevation.
- macOS: LaunchAgents plists; login items.
- Linux: `.desktop` autostart files (`Hidden=true` to disable); systemd user units.
- No `delete` method exists on the trait, by design.

### audit
- Append-only JSONL at the OS app-data dir: `{ts, action, path, bytes, mode, outcome, error?}`.
- Exposed in the UI via "View log".

## Platform handling
- Use `#[cfg(target_os = "...")]` modules under `platform/`; shared logic stays OS-agnostic.
- Use the `dirs` crate for well-known locations; avoid hardcoding user paths.
- Windows: handle long paths, junctions and reparse points, and files locked by other processes.
- Test with fixtures in temp dirs. **Never run destructive tests against real user directories.**

## Tauri IPC sketch
Commands (all async, run on a worker pool):
- `scan_junk() -> ScanId` (progress arrives as events)
- `get_scan_result(ScanId) -> ScanResult`
- `clean(plan: CleanPlan) -> CleanReport`
- `find_dupes(opts) -> DupeId`, `resolve_dupes(selection)`
- `list_startup()`, `set_startup_enabled(id, bool)`
- `cancel(OperationId)`
- `get_disclaimer_status()`, `accept_disclaimer(version)`

Events: `progress { op_id, phase, done, total, current_path }`, `finished { op_id }`.

## Error handling and logging
- `thiserror` for library errors; `anyhow` only in binaries.
- `tracing` for logs; file appender in the app-data dir. Do not log file contents.

## Testing strategy
- Unit: safety rules (heavy emphasis), target definitions, hashing pipeline.
- Integration: temp-dir fixtures through the full scan, plan, execute flow.
- Property tests (`proptest`) for path authorization edge cases.
- CI matrix: ubuntu, macos, windows.
- Manual: real-machine dry runs per release.

## Security and privacy
- No network access except the optional update check.
- No telemetry by default.
- Least privilege: user-level only in v1. If elevated cleaning is added later, it lives in a separate, minimal, audited helper.
