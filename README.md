<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/tidy-logo-dark.png">
    <img src="docs/assets/tidy-logo.png" alt="Tidy" width="420">
  </picture>
</h1>

[![CI](https://github.com/scttech/system_cleaner/actions/workflows/ci.yml/badge.svg)](https://github.com/scttech/system_cleaner/actions/workflows/ci.yml)

A cross-platform (Windows, macOS, Linux) system cleanup utility with a polished, friendly GUI. Built with a Rust core and a Tauri 2 shell.

> **Status:** Pre-release. The core, command-line tool and desktop app are working; installers can be built but are untested and unsigned, and auto-update is built but needs a signing key before it works. See [ROADMAP.md](docs/ROADMAP.md).

**Is it safe? What does it delete?** See the [FAQ](docs/FAQ.md). Changes are listed in the [CHANGELOG](CHANGELOG.md).

## Why

Commercial "PC optimizer" suites inflate their findings ("37,742 issues!") to upsell users. Tidy reports real, verifiable numbers ("6.9 GB reclaimable"), never touches anything without review, and is free and open.

## Features

1. **Junk cleanup:** temp files, caches, trash, logs, crash dumps, update leftovers.
2. **Disk space view:** a treemap of what is using your disk, and your largest files. Read-only.
3. **Duplicate finder:** size, then partial hash, then full BLAKE3 hash. The user picks what to remove, and at least one copy is always kept.
4. **Startup manager:** list and *disable* (never delete) startup entries on each OS.
5. **Undo and history:** startup changes and registry cleanups are recorded and can be reversed, but only if nothing has changed them since.
6. **Read-only insights:** memory use and stale registry entries, reported honestly rather than "fixed".
7. **Broken shortcut cleanup (Windows):** pick the ones to remove; they go to the Recycle Bin.
8. **Opt-in registry cleanup (Windows):** a narrow set of the current user's stale entries, backed up first and undoable. CLI only for now.
9. **Old files finder:** large files that have not changed in months or years. You pick what goes to the Trash.
10. **Scheduled scans:** daily, weekly or monthly, with an optional email report sent through your own mail account. A scheduled scan never cleans anything.

## Try it

```
cargo run -p tidy-cli -- scan          # read-only
cd app && npm install && npm run tauri dev   # the desktop app
cd app && npm run tauri build                # an installer for this OS
```

Installers for all three systems can also be built on GitHub: **Actions**, **Installers**, **Run workflow**. They are not code-signed, so your system will warn you before opening them.

The desktop app needs Node.js and Rust (and WebView2 on Windows, preinstalled on Windows 11). Cleaning actions always preview first; see `cargo run -p tidy-cli -- --help` for the command-line tool.

## Principles

- **Dry-run by default.** Scan, review, then clean.
- **Allow-list, not block-list.** Only explicitly defined paths are ever candidates.
- **Reversible where possible.** Trash instead of permanent delete for anything that is not pure cache.
- **User-level only (v1).** No admin/root.
- **Honest reporting.** Real numbers, no fear marketing.
- **Audit log** of every action.

See [SAFETY.md](docs/SAFETY.md) for the full safety model and the "as-is" disclaimer.

## Tech stack

| Layer | Choice |
|---|---|
| Core logic | Rust (workspace crate `tidy-core`, no UI dependencies) |
| Desktop shell | Tauri 2 |
| Frontend | Svelte + TypeScript (Vite) |
| Hashing | `blake3` |
| Trash | `trash` crate |
| Dirs | `dirs` crate |
| Parallel walk | `rayon` |
| CI/CD | GitHub Actions (Windows, macOS, Linux builds) |

See [ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Repo layout

```
tidy/
├─ Cargo.toml                # workspace
├─ crates/
│  ├─ tidy-core/             # all logic, fully testable headless
│  ├─ tidy-cli/              # thin CLI over core (dev and testing tool)
│  └─ tidy-notify/           # scheduled scan runner and email report (the only network code)
├─ app/                      # Tauri 2 app (own Cargo workspace; own CI job)
│  ├─ src-tauri/             # Rust side: commands + events wrapping tidy-core
│  └─ src/                   # Svelte frontend
├─ docs/                     # ARCHITECTURE.md, SAFETY.md, ROADMAP.md, QA.md, FAQ.md
├─ docker/  scripts/         # disposable Linux container for real-clean end-to-end checks
├─ LICENSE
├─ README.md  CLAUDE.md
└─ .github/workflows/
```

## License

MIT. See [LICENSE](LICENSE), which includes a no-warranty clause.
