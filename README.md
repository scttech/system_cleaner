# Tidy (working name)

A cross-platform (Windows, macOS, Linux) system cleanup utility with a polished, friendly GUI. Built with a Rust core and a Tauri 2 shell.

> **Status:** Planning. See [ROADMAP.md](docs/ROADMAP.md).

## Why

Commercial "PC optimizer" suites inflate their findings ("37,742 issues!") to upsell users. Tidy reports real, verifiable numbers ("6.9 GB reclaimable"), never touches anything without review, and is free and open.

## Features (planned)

1. **Junk cleanup:** temp files, caches, trash, logs, crash dumps, update leftovers.
2. **Duplicate finder:** size, then partial hash, then full BLAKE3 hash. The user picks what to remove, and at least one copy is always kept.
3. **Startup manager:** list and *disable* (never delete) startup entries on each OS.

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
| Parallel walk | `walkdir` / `ignore` + `rayon` |
| CI/CD | GitHub Actions (Windows, macOS, Linux builds) |

See [ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Repo layout (target)

```
tidy/
├─ Cargo.toml                # workspace
├─ crates/
│  ├─ tidy-core/             # all logic, fully testable headless
│  └─ tidy-cli/              # thin CLI over core (dev and testing tool)
├─ app/                      # Tauri 2 app
│  ├─ src-tauri/             # Rust side: commands + events wrapping tidy-core
│  └─ src/                   # Svelte frontend
├─ docs/                     # ARCHITECTURE.md, SAFETY.md, ROADMAP.md
├─ LICENSE
├─ README.md  CLAUDE.md
└─ .github/workflows/
```

## License

MIT. See [LICENSE](LICENSE), which includes a no-warranty clause.
