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
- [x] **Disable/enable only.** The `StartupBackend` trait has no delete method; ids are validated so they cannot name a path outside the startup folder; every change (and refusal) is audited. Added later: removing a current-user entry whose program is gone (`tidy startup remove`, Windows), backed up and undoable
- [x] CLI: `tidy startup list [--json]`, `tidy startup disable <id>`, `tidy startup enable <id>`

- [x] Confirmation: `startup disable|enable` are previews unless `--yes` is given, and ask for a typed `yes` in a terminal. Every change is saved in the change journal; `tidy history` lists changes and `tidy undo <id> [--yes]` reverses one only if the entry is still exactly as Tidy left it
- [x] Opt-in registry cleanup (Windows, current user only): `tidy registry list|clean`. Only direct children of HKCU `Uninstall` / `App Paths` whose target is gone; HKLM and Run entries stay report-only. A verified backup (`.json` for undo plus a double-clickable `.reg`) is written and the change journaled *before* any key is deleted; if that fails nothing is removed. Preview by default, `--yes` plus typed confirmation to act. `tidy undo` recreates a key only if it does not exist now (never overwrites a key that came back), verifies the restored key matches the backup, and audits each step. Real-registry code is tested only under a throwaway HKCU key (`--ignored`)

## Phase 6: Tauri GUI
- [x] Scaffold Tauri 2 + Svelte 5 + TS app wrapping `tidy-core` (`app/`; the Rust adapter in `app/src-tauri` is deliberately outside the main Cargo workspace and has its own CI job)
- [x] IPC: commands for scan/plan/clean, duplicates, startup, history/undo, insights, settings; `progress` and `finished` events; `cancel(op_id)`. The UI never sends paths back: it refers to scan and duplicate results by index, so every plan consists only of paths the core found and still goes through `safety::authorize`
- [x] Screens
  - [x] **First-run disclaimer** (checkbox gate, Continue/Quit; acceptance stored in `settings.json` and re-asked when `DISCLAIMER_VERSION` changes; the text lives in `tidy-core`)
  - [x] Dashboard: one big Scan button, category cards with real sizes, rebuild cost and warnings, optional read-only insights
  - [x] Review: expandable categories, tri-state category checkboxes, per-item checkboxes (largest first, paged), risk badges, confirmation dialog with Preview only / Clean now
  - [x] Clean: progress, cancel, result summary (freed space, items left alone and why)
  - [x] Duplicates: folder picker, grouped view, oldest/newest/shortest suggestions (decided by the core), last copy of a group locked, confirmation. File preview (images and the start of text files) added later
  - [x] Startup: list and on/off switches with confirmation, undo via History. Plain-English explanation is generic; there are no per-program descriptions (no reliable source)
  - [x] History: reversible changes, preview then undo (refused if changed since)
  - [x] Settings: theme, in-use detection, Advanced categories, minimum ages (global and per category), excluded folders, where the audit log, undo journal and settings live (shown, not openable)
  - [x] About: version, license, disclaimer text
  - [ ] Not done: a GUI for `tidy registry clean` (CLI only for now, deliberately, as the riskiest operation)
- [x] Accessibility pass: landmarks and skip link, labelled controls and `role="switch"` toggles, native `<dialog>` modals (focus trap, Escape, safe button first), live regions for progress and results, visible focus rings, `prefers-reduced-motion` and forced-colors support, all text colors checked for WCAG AA contrast (4.5:1) in both themes (this found and fixed a failing dark-theme danger button). Not done: testing with a real screen reader
- [x] Dark/light theme following the OS, with a manual override in Settings

## Phase 7: Polish and packaging
- [x] App icon, branding, onboarding copy written for non-technical users (icon and logo from `docs/assets/tidy-logo-original.png`; the welcome screen explains scan, review, clean in plain language)
- [~] Installers: NSIS (Windows, per-user), DMG (macOS, universal), AppImage/deb (Linux), built by the `Installers` workflow (not yet run in CI; none installed and tested yet). No MSI: it installs machine-wide and needs elevation
- [ ] Code signing: Windows cert, Apple Developer ID + notarization. On hold: needs paid certificates. Until then macOS builds are ad-hoc signed, both systems warn on first launch, and releases ship `SHA256SUMS.txt` so downloads can be checked (see the README)
- [x] Auto-update (Tauri updater), signed update manifests. Opt-in check; install only on request. Turned on once the maintainer adds the signing key (see QA.md); not yet exercised against a real release
- [x] Crash handling; no telemetry by default (any telemetry must be opt-in). A panic writes `crash.json` locally, the next launch shows it, and a failed background operation reports an error instead of hanging. There is no telemetry
- [ ] Manual QA matrix: Win 10/11, macOS (Intel + Apple Silicon), Ubuntu + Fedora (checklist written in [QA.md](QA.md); not yet run)

## Phase 8: Release and beyond
- [~] v0.1 public beta, GitHub Releases, CHANGELOG (version 0.1.0, [CHANGELOG](../CHANGELOG.md), draft-release workflow and reporting templates done; not yet tagged or published. Run [QA.md](QA.md) first)
- [~] Docs site / FAQ ("Is it safe?", "What does it delete?") ([FAQ.md](FAQ.md) written; no separate site)
- [x] Disk space visualizer (`tidy usage`, and the Disk space screen: treemap, folder list, largest files; read-only)
- [x] Advanced settings with Restore defaults
- [ ] Next features, in order (small to large):
  - [x] Show in Explorer / Finder from Duplicates and Disk space
  - [x] Search and sort on Review and Duplicates
  - [x] File preview for duplicates (images and text)
  - [x] Broken shortcut cleanup (Windows): `tidy shortcuts`, and a Shortcuts screen
  - [x] Cleanup summary: space freed over time, from the audit log (`tidy summary`, and on the History screen)
  - [x] Old files finder (large files untouched for a year): `tidy old`, and an Old files screen
  - [x] Scheduled scans with an optional email report (never cleans by itself)
  - [x] Auto-update (also listed under Phase 7)
  - [x] Privacy cleaner (opt-in, cookies and history): `tidy privacy`, and the Privacy screen. Firefox history is left out because it shares a file with bookmarks
  - [x] System-level cleanup (opt-in): `tidy system`, and the System cleanup screen. Uses the system's own tools instead of an elevated helper of ours ([why](ARCHITECTURE.md#system-cleanup)). Not yet run for real on any system
- [ ] Ideas backlog: localization

---

## Definition of done (every phase)
- Unit and integration tests pass on all 3 OSes in CI
- `cargo clippy -- -D warnings` clean
- No code path deletes anything without passing the safety layer
- Docs updated (README/ARCHITECTURE/SAFETY if behavior changed)

## Explicit non-goals
- Registry "cleaning" as an optimization (no real benefit, real risk). Reporting is the default; the only cleanup is the opt-in, narrow, backed-up and undoable `tidy registry clean` (see SAFETY.md rule 18)
- RAM "optimizers" / stopping processes. Read-only memory reporting is allowed; acting on it is not
- Automatic uninstalling of apps
- Fear-based "issues found" counts
- Running Tidy as administrator/root, or an elevated helper of our own (see [ARCHITECTURE.md](ARCHITECTURE.md#system-cleanup))
