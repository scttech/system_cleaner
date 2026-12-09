# ROADMAP

Legend: [ ] todo, [~] in progress, [x] done

Guiding rule: **core first, CLI second, GUI third.** Every feature is proven headless in `tidy-core` and `tidy-cli` before any UI is built on it.

## Open decisions (resolve in Phase 0)

- [x] Final product name: keep "Tidy" (crate-name conflicts still to check before publishing)
- [x] License: MIT
- [x] Frontend framework: Svelte + TypeScript
- [x] Minimum supported OS versions: Win 10+, macOS 12+, Ubuntu 22.04+

---

## Phase 0: Project setup
- [x] Init git repo, cargo workspace (`tidy-core`, `tidy-cli`)
- [x] Add LICENSE, README, SAFETY, ARCHITECTURE, CLAUDE.md
- [~] Set up `rustfmt`, `clippy` (deny warnings in CI), `cargo-deny` (configs written; cargo-deny unverified locally)
- [~] GitHub Actions: build and test on Windows, macOS, Linux (workflow written, not yet run; no remote)
- [x] Decide logging/tracing approach: `tracing` in core, `tracing-subscriber` in CLI, file appender added with the GUI

## Phase 1: Core scaffolding and safety layer (no deletions yet)
- [x] `safety` module
  - [x] Protected-path list (system dirs, home root, Documents/Pictures/etc.), per OS
  - [x] Canonicalize paths; refuse anything outside the allow-list root
  - [x] Symlink policy: never follow out of a target root
  - [x] Unit tests for path-escape attempts (`..`, symlinks, junctions on Windows) (Unix/macOS code type-checks and lints clean, but its tests have only been run on Windows so far; CI will cover them)
- [x] `plan` model: `ScanResult` to `CleanPlan` to `CleanReport` (serde-serializable)
- [x] Audit log writer (append-only JSONL: timestamp, action, path, bytes, outcome)
- [x] Dry-run is the *only* mode at this stage (no executor exists yet)

## Phase 2: Junk scanner (read-only)
- [x] Target definition format (Rust structs or TOML): id, label, description, risk level, per-OS paths, glob filters, min-age
- [x] Scanner: parallel walk, size accumulation, skip locked/unreadable files gracefully
- [x] Windows targets: `%TEMP%`, Recycle Bin, browser caches, thumbnail cache, crash dumps, WER reports, Delivery Optimization, Windows Update download cache (flag as needs-elevation, opt-in)
- [x] macOS targets (written and lint-checked for macOS; not yet run on a Mac, CI will): `~/Library/Caches`, Trash, user logs, browser caches, Xcode DerivedData
- [x] Linux targets (written and lint-checked for Linux; not yet run on Linux, CI will): `~/.cache`, Trash, user-owned `/tmp`, browser caches; system journal/package caches (elevation, opt-in, later)
- [x] CLI: `tidy scan [--json] [--advanced] [--items]` prints per-category totals
- [x] Verify results against a real machine and compare with Norton's "7.36 GB" claim. Result (Windows dev machine, real `%TEMP%`, `--min-age 0 --no-in-use-check`): browser caches 898 MiB (941 MB) vs Norton's 949.79 "browser junk", within 1%. Non-browser junk 1.9 GiB (2.1 GB) vs Norton's 7.36 GB "system junk"; the remaining ~5 GB is not reproducible without Norton's per-item list and most likely sits in elevation-only or non-junk system areas (Windows Update download cache 0.7 GiB, Windows\Logs 0.4 GiB, Package Cache 1.4 GiB, ...). Norton's other "issues" (registry keys, process counts, broken shortcuts, "Cloud Cleaner" estimate) are explicit non-goals or not measurements of this machine.

## Phase 2b: Developer caches and insights (added after the Norton comparison)
- [x] `Impact` (rebuild cost none/low/moderate/high + plain-English note) on every target, shown in `tidy scan` and in JSON; Moderate/High are always called out
- [x] Developer cache targets (Review risk, 7-day default age): npm, Yarn, pip, Cargo, Gradle, Go build, NuGet http cache, JetBrains caches/indexes, Playwright and Puppeteer browsers, plus Maven `~/.m2/repository` (High rebuild; warns that locally installed artifacts may be unrecoverable) and the pnpm store (warns that hard links make the freed space smaller than shown; both Trash mode). General caches exclude them so nothing is double-counted
- [x] Read-only `insights`: memory pressure and top programs (replaces "N processes are slowing your PC" with real numbers), stale registry references on Windows (Uninstall, App Paths, Run/RunOnce). `tidy insights [--json]`
- [x] Read-only broken-shortcut report (`insights::shortcuts`, a pure `.lnk` parser; Desktop, Start Menu and Recent; only plain local targets the OS says are *not found* are called broken, everything else is "not judged"). Report only: Tidy never deletes shortcuts
- [x] Real clean verified in a disposable Linux container (`docker/Dockerfile`, `scripts/e2e-linux.sh`): runs the full test suite as a normal user, then `tidy clean --yes` and `tidy dupes-clean --yes` against a synthetic home. Windows-specific behavior (Recycle Bin, sharing violations, junctions) still needs a Windows VM; not automated
- Scope note: registry cleaning and RAM/process "optimizing" remain non-goals. Insights only *report*; Tidy never writes to the registry or stops a process.

## Phase 3: Junk cleaner (execution)
- [x] Executor: pure-cache targets use delete; everything else uses `trash` (`clean` module; dry-run by default)
- [x] Skip in-use files, report skipped count and bytes
- [x] Per-item selection (plan can exclude categories or paths): `--include-target`, `--exclude-target`, `--exclude-path`, or edit the plan
- [x] Re-validate each path against safety layer *at execution time* (not just scan time). This also re-applies the target's own rules (age, filter, excludes, owner, links, in-use), so an edited plan cannot widen what is deletable
- [x] CLI: `tidy clean --plan plan.json [--yes]` (without `--yes` it is a dry run); plans come from `tidy scan --save-plan`
- [x] Integration tests against temp directory fixtures (never real user dirs in tests). The one test that touches the real Trash is `#[ignore]`d

## Phase 4: Duplicate finder
- [x] Pipeline: group by size, then partial hash (first/last N KB), then full BLAKE3
- [x] Configurable roots, min size, ignore patterns, exclude system/app dirs
- [x] Output: groups with files, sizes, modified dates
- [x] Rules: always keep at least one per group (enforced in core: plan validation, and the executor re-verifies a kept copy's content before removing anything); never auto-select; `--keep oldest|newest|shortest` only when asked, with a plan to review
- [x] Deletion goes to Trash only
- [x] Handle hardlinks (same inode is not a duplicate) and cancellation
- [x] CLI: `tidy dupes <paths...>` and `tidy dupes-clean --plan FILE [--yes]` (dry run by default)
- [x] Benchmarks on large trees: `#[ignore]`d `large_tree_benchmark` test (run with `--ignored --nocapture`)

## Phase 5: Startup manager
- [x] Common `StartupEntry` model: id, name, command, source, scope, location, enabled, can_toggle. Publisher and impact are not done (no reliable source without reading file version info or telemetry)
- [x] Windows: HKCU/HKLM `Run` and the Startup folders (user and common) are listed; HKLM and common entries are read-only. Disable/enable writes only the per-user `StartupApproved` value (the flag Task Manager uses) and never touches the `Run` values or files. Not done: `RunOnce`, scheduled tasks
- [x] macOS: `~/Library/LaunchAgents` (disable renames `x.plist` to `x.plist.disabled`, never overwrites; `launchctl` is not used because it cannot be tested here). Not done: login items; compile-checked only, never run on a Mac
- [x] Linux: `~/.config/autostart/*.desktop` (`Hidden=true`); machine-wide entries from `XDG_CONFIG_DIRS` are disabled with a user-level override and the system file is never edited. Not done: systemd `--user` units
- [x] **Disable/enable only. Never delete entries.** The `StartupBackend` trait has no delete method; ids are validated so they cannot name a path outside the startup folder; every change (and refusal) is audited
- [x] CLI: `tidy startup list [--json]`, `tidy startup disable <id>`, `tidy startup enable <id>`

- [x] Confirmation: `startup disable|enable` are previews unless `--yes` is given, and ask for a typed `yes` in a terminal. Every change is saved in the change journal; `tidy history` lists changes and `tidy undo <id> [--yes]` reverses one only if the entry is still exactly as Tidy left it
- [x] Opt-in registry cleanup (Windows, current user only): `tidy registry list|clean`. Only direct children of HKCU `Uninstall` / `App Paths` whose target is gone; HKLM and Run entries stay report-only. A verified backup (`.json` for undo plus a double-clickable `.reg`) is written and the change journaled *before* any key is deleted; if that fails nothing is removed. Preview by default, `--yes` plus typed confirmation to act. `tidy undo` recreates a key only if it does not exist now (never overwrites a key that came back), verifies the restored key matches the backup, and audits each step. Real-registry code is tested only under a throwaway HKCU key (`--ignored`)

## Phase 6: Tauri GUI
- [ ] Scaffold Tauri 2 + Svelte + TS app wrapping `tidy-core`
- [ ] IPC: commands for scan/plan/clean; events for streaming progress and cancellation
- [ ] Screens
  - [ ] **First-run disclaimer** (accept to proceed; stored locally; see SAFETY.md)
  - [ ] Dashboard: one big Scan button, category cards with real sizes
  - [ ] Review: expandable categories, per-item checkboxes, risk badges
  - [ ] Clean: progress, cancel, result summary (freed space, skipped items)
  - [ ] Duplicates: grouped view, preview, safe-selection helpers
  - [ ] Startup: list, toggle, plain-English descriptions
  - [ ] Settings: exclusions, age thresholds, theme, log location
  - [ ] About: version, license, disclaimer text
- [ ] Accessibility pass (keyboard nav, contrast, screen reader labels)
- [ ] Dark/light theme following OS

## Phase 7: Polish and packaging
- [ ] App icon, branding, onboarding copy written for non-technical users
- [ ] Installers: MSI/NSIS (Windows), DMG (macOS), AppImage/deb (Linux)
- [ ] Code signing: Windows cert, Apple Developer ID + notarization (when distributing)
- [ ] Auto-update (Tauri updater), signed update manifests
- [ ] Crash handling; no telemetry by default (any telemetry must be opt-in)
- [ ] Manual QA matrix: Win 10/11, macOS (Intel + Apple Silicon), Ubuntu + Fedora

## Phase 8: Release and beyond
- [ ] v0.1 public beta, GitHub Releases, CHANGELOG
- [ ] Docs site / FAQ ("Is it safe?", "What does it delete?")
- [ ] Ideas backlog: scheduled cleanups, large-file explorer / disk usage treemap, privacy cleaner (opt-in, cookies/history), elevated helper for system caches (separate, carefully audited), localization

---

## Definition of done (every phase)
- Unit and integration tests pass on all 3 OSes in CI
- `cargo clippy -- -D warnings` clean
- No code path deletes anything without passing the safety layer
- Docs updated (README/ARCHITECTURE/SAFETY if behavior changed)

## Explicit non-goals
- Registry "cleaning" (no real benefit, real risk). Read-only reporting is allowed (see `insights`); modifying is not
- RAM "optimizers" / stopping processes. Read-only memory reporting is allowed; acting on it is not
- Automatic uninstalling of apps
- Fear-based "issues found" counts
- Admin/root operations in v1
