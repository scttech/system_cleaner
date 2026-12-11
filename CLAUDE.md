# CLAUDE.md

Guidance for Claude Code when working in this repository.

## Project
Cross-platform (Windows, macOS, Linux) system cleanup utility. Rust core (`tidy-core`), CLI (`tidy-cli`), and a Tauri 2 + Svelte GUI. Read `README.md`, `docs/ARCHITECTURE.md`, `docs/SAFETY.md`, and `docs/ROADMAP.md` first. Work through the roadmap in phase order. Update checkboxes as you complete items.

## Hard rules
- **Safety first.** Never write code that deletes or modifies user files without going through `safety::authorize` and the `AuthorizedPath` type. Do not add bypasses, "force" flags, or shortcuts.
- **Never run destructive code against real user directories**, including this machine's home, temp, or cache folders. Tests use temp-dir fixtures only (`tempfile` crate). Scans (read-only) against real paths are fine; clean/delete runs are not, unless the user explicitly asks.
- `tidy-core` must not depend on Tauri or any UI crate.
- No RAM "optimizers", no auto-uninstall, no deleting startup entries (disable/enable only), with one exception: a current-user entry whose program definitely no longer exists may be removed on request through `startup::remove`, which backs it up first and is undoable. Read-only reports about the registry and processes (`insights`) are allowed; never stop a process, with one exception: on Windows, on request, a Chrome, Edge or Brave that is running with no window (the background mode that keeps its files locked) may be ended through `privacy::stop_browser`, which checks again for windows at that moment, never takes a process id from the UI, and is audit-logged. Registry writes exist in exactly three places: the startup manager's per-user `StartupApproved` toggle, `startup::remove` and its undo (one value in the current user's `Run` key), and the opt-in `tidy registry clean` (current user's `Uninstall`/`App Paths` children only, backed up first, undoable). All go through the `regclean`/startup safety paths. Never write to the registry anywhere else, and never against this machine's real registry in tests (throwaway scratch keys only).
- User-level by default. Tidy never runs elevated and ships no elevated helper. The only exception is `system_clean`: opt-in, a fixed list of the operating system's own tools, each run through the system's permission prompt (why: docs/ARCHITECTURE.md, "System cleanup"). Never add a task that takes a user-supplied path or argument.
- Updates are never installed without a click. Never generate, read or commit the update signing key.
- No telemetry. No network calls besides the optional update check and the opt-in email report (`tidy-notify`, to the mail server the user typed in; encrypted unless the user explicitly chooses "None", and "Auto" never falls back to unencrypted; password only in the OS keychain). `tidy-core` makes no network calls.
- Scheduled runs scan only. They never clean.

## Conventions
- Rust 2021+, stable toolchain. `cargo fmt` and `cargo clippy -- -D warnings` must pass.
- Errors: `thiserror` in libraries, `anyhow` in binaries.
- Logging: `tracing`. Never log file contents.
- OS-specific code lives in cfg-gated modules under `platform/`. Keep shared logic OS-agnostic.
- Prefer small, well-tested functions; the safety module needs the most tests (path escape, symlinks, junctions, protected paths).
- Frontend: Svelte + TypeScript, no business logic in the UI. The UI only renders state and calls Tauri commands.

## Commands (fill in as the repo is built)
```
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo run -p tidy-cli -- scan --json
cargo run -p tidy-cli -- targets
cargo run -p tidy-cli -- insights
cargo run -p tidy-cli -- usage <PATH>   # read-only
cargo run -p tidy-cli -- summary
cargo run -p tidy-cli -- system list   # `system run <id>` without --yes previews; never pass --yes while developing (it cleans this machine's system files)
cargo run -p tidy-cli -- old <PATH>...   # read-only; never use `--remove ... --yes` on real folders while developing
cargo run -p tidy-cli -- scheduled-scan --no-email   # read-only scan with the app's settings; never send real mail or create a real scheduled task while developing
cargo run -p tidy-cli -- shortcuts list   # `shortcuts clean --yes` moves real shortcuts: do not run it while developing
cargo run -p tidy-cli -- leftovers list   # `leftovers clean --yes` moves real folders: do not run it while developing
cargo run -p tidy-cli -- privacy list   # `privacy clear ... --yes` moves real cookies and history: do not run it while developing
cargo run -p tidy-cli -- startup list   # disable/enable/remove <id> --yes change real startup entries: do not run against this machine while developing
cargo run -p tidy-cli -- dupes <PATH>... [--keep oldest --save-plan dupes.json]   # then: dupes-clean --plan dupes.json (dry run; --yes to act)
# Real-clean verification in a disposable Linux container (never on the host):
docker build -f docker/Dockerfile -t tidy-e2e . && docker run --rm tidy-e2e
# Plans: scan --save-plan plan.json, then clean --plan plan.json (dry run; add --yes to act).
# Never pass --yes against this machine's real directories while developing.
# GUI (once scaffolded)
cd app && npm install && npm run tauri dev
```

## Workflow expectations
- Before starting a phase, restate the plan briefly and note any deviations from docs/ROADMAP.md.
- Make the core feature work in the CLI before building its GUI screen.
- When behavior changes, update the relevant doc in the same change.
- If unsure whether a path is safe to touch, treat it as protected and ask.

## Decisions
Resolved in Phase 0: name "Tidy", MIT, Svelte, Win 10+ / macOS 12+ / Ubuntu 22.04+.
