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
4. **Startup manager:** list and *disable* startup entries on each OS. On Windows, an entry whose program no longer exists can also be removed, with undo.
5. **Undo and history:** startup changes and registry cleanups are recorded and can be reversed, but only if nothing has changed them since.
6. **Read-only insights:** memory use and stale registry entries, reported honestly rather than "fixed".
7. **Broken shortcut cleanup (Windows):** pick the ones to remove; they go to the Recycle Bin.
8. **Opt-in registry cleanup (Windows):** a narrow set of the current user's stale entries, backed up first and undoable. CLI only for now.
9. **Old files finder:** large files that have not changed in months or years. You pick what goes to the Trash.
10. **Scheduled scans:** daily, weekly or monthly, with an optional email report sent through your own mail account. A scheduled scan never cleans anything.
11. **System cleanup (Windows and Linux, off by default):** frees space that needs administrator rights, by running your system's own cleanup tools.

## Download and install

Installers are on the [Releases page](https://github.com/scttech/system_cleaner/releases).

### You will see a warning

**Tidy is not code-signed.** Code signing needs paid certificates, which this project does not have. Your system therefore cannot tell who made the installer, and will warn you the first time:

| System | What you see | To continue |
|---|---|---|
| Windows | "Windows protected your PC" | Click **More info**, then **Run anyway** |
| macOS | The app cannot be opened because the developer cannot be verified | Try to open it once, then go to **System Settings**, **Privacy & Security**, and click **Open Anyway** |
| Linux | Usually nothing. An `.AppImage` has to be made executable first | `chmod +x Tidy_*.AppImage` |

Only continue if you downloaded the file from the Releases page above and its hash matches.

### Check the file's hash

Each release includes a file called `SHA256SUMS.txt`, listing the SHA-256 hash of every download. If the hash of your file matches, it is exactly the file that was released: not damaged, and not swapped for something else along the way.

Run the command for your system in the folder you downloaded to (replace `0.1.0` with the version you have).

**Windows** (PowerShell):

```powershell
Get-FileHash .\Tidy_0.1.0_x64-setup.exe -Algorithm SHA256
```

Compare the `Hash` shown with the line for that file in `SHA256SUMS.txt`. Capital and small letters do not matter.

**macOS** (Terminal):

```sh
shasum -a 256 Tidy_0.1.0_universal.dmg
```

**Linux:**

```sh
sha256sum Tidy_0.1.0_amd64.AppImage    # or Tidy_0.1.0_amd64.deb
```

On macOS and Linux you can have the comparison done for you. Download `SHA256SUMS.txt` into the same folder and run the line for your system; it should print `OK` next to your file:

```sh
shasum -a 256 --ignore-missing -c SHA256SUMS.txt   # macOS
sha256sum --ignore-missing -c SHA256SUMS.txt       # Linux
```

If the hashes differ, delete the file and do not run it.

## Try it

```
cargo run -p tidy-cli -- scan          # read-only
cd app && npm install && npm run tauri dev   # the desktop app
```

The desktop app needs Node.js and Rust 1.90 or newer (and WebView2 on Windows, preinstalled on Windows 11). Cleaning actions always preview first; see `cargo run -p tidy-cli -- --help` for the command-line tool.

## Build the installer

Run these from the repository folder. Do the same to rebuild after changing the code.

```
cd app
npm install          # first time, and whenever dependencies change
npm run tauri build
```

The build makes an installer for the system you run it on. `0.1.0` in the names below is the version in `app/src-tauri/tauri.conf.json`.

| System | Where the installer lands |
|---|---|
| Windows | `app/src-tauri/target/release/bundle/nsis/Tidy_0.1.0_x64-setup.exe` |
| macOS | `app/src-tauri/target/release/bundle/dmg/` (a `.dmg` file) |
| Linux | `app/src-tauri/target/release/bundle/deb/` (a `.deb` file) and `app/src-tauri/target/release/bundle/appimage/` (an `.AppImage` file) |

On Windows you can also run the app without installing it: `app/src-tauri/target/release/tidy-app.exe`.

Installers for all three systems can also be built on GitHub: **Actions**, **Installers**, **Run workflow**. Pushing a version tag such as `v0.1.0` also creates a draft release, including `SHA256SUMS.txt`.

Installers you build yourself are not code-signed either. To get the hash of one, use the commands under [Check the file's hash](#check-the-files-hash). A build made on your own computer will not have the same hash as the released file, even from the same code.

## Principles

- **Dry-run by default.** Scan, review, then clean.
- **Allow-list, not block-list.** Only explicitly defined paths are ever candidates.
- **Reversible where possible.** Trash instead of permanent delete for anything that is not pure cache.
- **No admin rights by default.** Only the opt-in system cleanup asks for them, and only to run your system's own tools.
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
