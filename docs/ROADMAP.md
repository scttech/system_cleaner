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

## Phase 3: Junk cleaner (execution)
- [ ] Executor: pure-cache targets use delete; everything else uses `trash`
- [ ] Skip in-use files, report skipped count and bytes
- [ ] Per-item selection (plan can exclude categories or paths)
- [ ] Re-validate each path against safety layer *at execution time* (not just scan time)
- [ ] CLI: `tidy clean --plan plan.json --yes`
- [ ] Integration tests against temp directory fixtures (never real user dirs in tests)

## Phase 4: Duplicate finder
- [ ] Pipeline: group by size, then partial hash (first/last N KB), then full BLAKE3
- [ ] Configurable roots, min size, ignore patterns, exclude system/app dirs
- [ ] Output: groups with files, sizes, modified dates
- [ ] Rules: always keep at least one per group; never auto-select; optional "suggest" (oldest, shortest path) the user can accept
- [ ] Deletion goes to Trash only
- [ ] Handle hardlinks (same inode is not a duplicate) and cancellation
- [ ] CLI: `tidy dupes <paths...>`
- [ ] Benchmarks on large trees

## Phase 5: Startup manager
- [ ] Common `StartupEntry` model: id, name, command, source, enabled, publisher (if known), impact (if known)
- [ ] Windows: HKCU/HKLM Run and RunOnce (read HKLM, write HKCU only), Startup folder, StartupApproved toggle for disable, scheduled tasks (read-only at first)
- [ ] macOS: `~/Library/LaunchAgents` (disable via `launchctl` or moving plist), login items
- [ ] Linux: `~/.config/autostart/*.desktop` (set `Hidden=true`), systemd `--user` units
- [ ] **Disable/enable only. Never delete entries.**
- [ ] CLI: `tidy startup list|disable|enable`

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
- Registry "cleaning" (no real benefit, real risk)
- RAM "optimizers"
- Automatic uninstalling of apps
- Fear-based "issues found" counts
- Admin/root operations in v1
