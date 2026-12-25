# Contributing to Aether Suite

Thank you for your interest in contributing to **Aether Suite**. This project is built with a strict focus on native Windows 11 performance, minimal binary size (~2 MB), zero external runtimes, and 24/7 operational reliability.

---

## Engineering Principles

1. **Zero Bloat / Minimal Dependencies**: `Cargo.toml` intentionally depends only on `windows`, `serde`, and `serde_json`. Do not introduce new third-party crates when a clean pure-Rust or Win32/WinRT implementation suffices.
2. **Zero Compiler Warnings**: All targets (`lib`, `bin`, `tests`) must compile with zero warnings under `cargo check --all-targets`.
3. **Unidirectional Rust-MVVM**: Keep domain logic and state transitions in pure-Rust `viewmodel.rs` / `model.rs` modules free of Win32/GDI+ handles so they remain fast and unit-testable offline.
4. **Never Block `WndProc`**: File I/O, shell COM queries, network requests, image/ZIP encoding, and subprocess execution (`schtasks.exe`, `Everything64.dll`, DDC/CI) must run on background workers and post results via `WM_APP + N`.
5. **Re-entrancy & Capture Safety**:
   - Never invoke modal Win32 calls (`TrackPopupMenu`, `SHFileOperationW`, `IFileOpenDialog`, `ShowWindow(SW_MINIMIZE)`, `DestroyWindow`) while holding a `RefCell::borrow_mut` (`with_app`). Return a deferred operation enum and execute it outside `with_app`.
   - Always finalize mouse-up state inside `with_app` **before** calling `ReleaseCapture()`, as `ReleaseCapture()` dispatches `WM_CAPTURECHANGED` synchronously.
6. **Panic Safety (`panic = "abort"`)**: Release builds abort on panic. Never index UTF-8 strings by byte offsets without `char_indices()` / `is_char_boundary`, and never `.unwrap()` / `.expect()` on untrusted input, filesystem operations, or cross-thread initialization races.

---

## Development Setup

### Prerequisites
- Windows 11 (x64)
- [Rustup](https://rustup.rs/) with `x86_64-pc-windows-msvc` toolchain
- Visual Studio 2022 Build Tools (**Desktop development with C++** + **Windows 11 SDK**)

### Build & Test Commands

```powershell
# Type-check all targets (must produce 0 warnings)
cargo check --all-targets

# Run the complete unit test suite (runs fully offline, no GUI windows opened)
cargo test --lib

# Format check
cargo fmt --all -- --check

# Optimized release build (~2 MB stripped LTO binary)
powershell -ExecutionPolicy Bypass -File .\scripts\build.ps1

# Package portable ZIP + 1-click installer + SHA256SUMS.txt
powershell -ExecutionPolicy Bypass -File .\scripts\package_release.ps1
```

---

## Localization (`src/i18n/`)

Aether Suite supports **30 languages** via `tr(lang, uk, en_gb)` backed by `src/i18n/translations.tsv`.

- When adding a new user-facing string, append a tab-separated row to `src/i18n/translations.tsv` containing `en-GB` plus all 28 additional locale columns (29 columns total).
- Run `cargo test --lib i18n` to verify column completeness and non-empty translations across all 30 languages.

---

## Commit & Pull Request Guidelines

- Follow [Conventional Commits](https://www.conventionalcommits.org/):
  - `feat(spotlight): ...`
  - `fix(desktop2): ...`
  - `perf(render): ...`
  - `refactor(core): ...`
  - `docs: ...`
  - `chore(ci): ...`
- Keep pull requests focused on a single concern.
- Add unit tests for every bug fix, parser, state machine, or layout algorithm.
- Update `README.md` or `docs/ARCHITECTURE.md` when changing user-facing behavior or subsystem boundaries.

---

## Code of Conduct

Participation in this project is governed by our [Code of Conduct](./CODE_OF_CONDUCT.md).
