# Changelog

All notable changes to **Aether Suite** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [3.2.2] — 2026-12-25

### Fixed
- Embedded multi-resolution application icon on GNU `windres` toolchains in addition to MSVC `rc.exe` (`build.rs`).
- Restored native Windows 11 DWM accent colorization synchronization via `DwmSetColorizationParameters`.

---

## [3.2.1] — 2026-12-25

### Added
- Automatic system UI language detection on first launch across all 30 supported locales.
- Wallpaper-only Mica / Frosted backdrop extraction for clean translucent surfaces.

### Changed
- Cut idle memory footprint by ~84% through aggressive surface lifecycle management and GPU/CPU cache pruning.
- Scaled DirectWrite font metrics dynamically by per-monitor DPI (`WM_DPICHANGED`).
- Redesigned repository landing page with custom vector hero banner (`docs/images/aether-banner.svg`).

---

## [3.2.0] — 2026-12-25

### Added
- **Aether Spotlight Fast Preview**: asynchronous split-pane preview (`Space`, `Ctrl+Space`, `F3`, `→`, or `◉`) supporting images, multi-page PDFs with LRU prefetch, Office documents (`DOCX`/`XLSX`/`PPTX`/`ODT`), ZIP archives, numbered source code/text, interactive folder drill-down, and application cards.
- **30-language localization** updated for all Spotlight Fast Preview controls and hints.

### Fixed
- **Desktop 2.0 & Widget mouse capture**: moved `ReleaseCapture()` after `with_app(...)` in `WM_LBUTTONUP` across all modules so synchronous `WM_CAPTURECHANGED` no longer cancels icon drops or media seek commits.
- **Self-updater integrity & lifecycle**: verified IEEE CRC-32 & full PE section bounds for ZIP/EXE payloads up to 96 MiB, enforced WinHTTP `Content-Length` validation, and eliminated the Launcher self-kill race with clean `TrayIcon` teardown and `.exe.old` rollback.
- **Crash prevention (`panic = "abort"`)**: eliminated `OnceLock` initialization race in `theme_sync` and UTF-8 char-boundary panic in `clean_track_title`.
- **Non-destructive external config sync**: added pure-Rust JSONC parser and key-level merging with mandatory backup before updating VS Code and Windows Terminal settings.
- **Atomic persistence**: migrated all configuration stores to `atomic_write_file` (`MoveFileExW`) with `.corrupt.bak` recovery.
- **24/7 resource & Single-Process stability**: added RAII `ComInitGuard`, `OnceLock` DLL caching (`wlanapi`, `setupapi`, `BluetoothAPIs`, `Everything64`), `FILE_FLAG_OVERLAPPED` `DirWatcherGuard`, `SmtcBridge` `Drop`, WinRT stream closing, and bounded 192-entry zero-copy Direct2D `ID2D1Bitmap` caching.
- **UI responsiveness**: coalesced DDC/CI brightness commands in Control Center, offloaded blocking I/O (`Spotlight` index, `Everything` IPC, `Desktop2` drop/sync, streaming 64 KiB `Pocket` ZIP/JPG/NoEXIF, `schtasks.exe`) to background threads, replaced Control Center's 85 ms corner polling timer with an event-driven trigger, and added UTF-16 surrogate pair decoding in `WM_CHAR`.

---

## [3.1.0] — 2026-12-23

### Added
- Full 30-language localization engine (`src/i18n/translations.tsv`) with localized calendars and weather labels.
- Launcher surface mode selector (`Opaque` / `Translucent` / `Frosted Blur`) with adjustable blur intensity and debounced sliders.
- Strict `CF_HDROP` drag detection for Aether Pocket left-edge activation.

### Changed
- Redesigned visual language across Launcher, Control Center, Media Widget, and Desktop 2.0 with refined spacing, typography, and live theme tinting.
- Optimized Desktop 2.0 grid layout and eliminated drag micro-stutters across all modules.
- Adopted **PolyForm Noncommercial License 1.0.0**.

---

## [3.0.0] — 2026-12-23

### Added
- Unified **Direct2D + DirectWrite** `Canvas` rendering backend with automatic GDI+ fallback and `PixelLayerCache`.
- **Aether Spotlight** (`Alt + Space`) command palette with optional Voidtools Everything SDK acceleration.
- **Dev Quick Bar** in Control Center (Docker / WSL / VPN status + live local port manager).
- **Aether Pocket** (`Alt + P`) drop shelf with native OLE `DoDragDrop` and 1-click `ZIP`, `→ JPG`, and `NoEXIF` preparation.
- **Aether Sync 2.0** ecosystem theming for Windows 11 DWM, Windows Terminal, VS Code, Obsidian, Discord, and Firefox/Zen.
- Built-in GitHub Releases auto-updater and portable 1-click installer (`Install-AetherSuite.cmd`).

[3.2.2]: https://github.com/domrobo/Widgets/releases/tag/v3.2.2
[3.2.1]: https://github.com/domrobo/Widgets/releases/tag/v3.2.1
[3.2.0]: https://github.com/domrobo/Widgets/releases/tag/v3.2.0
[3.1.0]: https://github.com/domrobo/Widgets/releases/tag/v3.1.0
[3.0.0]: https://github.com/domrobo/Widgets/compare/v1...v3.1.0
