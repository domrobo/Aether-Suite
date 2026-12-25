# Aether Suite — System Architecture

This document describes the internal architecture, threading model, rendering pipeline, and core engineering invariants of **Aether Suite**.

---

## 1. High-Level Design

Aether Suite packages **7 desktop shell modules** inside a single pure-Rust Windows 11 executable (`AetherSuite.exe`) with `#![windows_subsystem = "windows"]` and zero external runtimes.

```mermaid
flowchart TB
    Entry["src/main.rs\n(CLI dispatcher & Single-Process / Multi-Process host)"]
    Entry --> Launcher["modules/launcher\nSettings Hub & Tray"]
    Entry --> Spotlight["modules/spotlight\nCommand Palette & Fast Preview"]
    Entry --> Desktop2["modules/desktop2\nTranslucent Desktop Curtain"]
    Entry --> Dashboard["modules/dashboard\nControl Center & Dev Quick Bar"]
    Entry --> Widget["modules/widget\nSMTC Media Player & Lyrics"]
    Entry --> Island["modules/island\nDynamic Top Pill"]
    Entry --> Pocket["modules/pocket\nOLE Drop Shelf & Share Prep"]

    Launcher & Spotlight & Desktop2 & Dashboard & Widget --> Render["render/\nCanvas trait -> Direct2D + DirectWrite / GDI+ fallback"]
    Render --> Surface["gdip::LayeredSurface\n32bpp PARGB DIB -> UpdateLayeredWindow"]
    Spotlight & Desktop2 --> Preview["services/preview/\nAsync QuickLookWorker + PreviewRegistry"]
    Launcher & Dashboard & Widget --> Core["core/\nConfigRepository, DirtyFlags, MediaHub, PixelLayerCache"]
    Launcher & Dashboard --> Sync["services/theme_sync & wallpaper_sync\nAether Sync 2.0 (DWM, Terminal, VS Code, Obsidian, Discord, Firefox)"]
```

---

## 2. Crate Layout

| Path | Responsibility |
| --- | --- |
| `src/core/` | Shared MVVM primitives: atomic `JsonFileStore` / `ConfigRepository`, `DirtyFlags`, `MediaHub` pub-sub broker, and `PixelLayerCache`. |
| `src/render/` | Backend-agnostic `Canvas` trait (`canvas.rs`), GPU-accelerated Direct2D + DirectWrite renderer with bounded 192-entry `ID2D1Bitmap` texture cache (`d2d.rs`), and GDI+ fallback (`gdiplus.rs`). |
| `src/modules/` | The 7 UI modules. Complex modules (`launcher`, `dashboard`, `desktop2`, `widget`) separate `model.rs`, `viewmodel.rs` (Win32-free, unit-tested), `view.rs`, and `window.rs`. |
| `src/services/` | Domain services: extensible `preview/` (`PreviewProvider` registry), `theme_sync.rs`, `wallpaper_sync.rs`, `spotlight_search.rs`, `dev_env.rs`, `share_prep.rs`, `explorer_sync.rs`, `ole_drop.rs`. |
| `src/i18n/` | Zero-allocation 30-language catalog (`translations.tsv`) and localized calendar/weather helpers (`calendar.rs`). |
| `src/suite_ipc.rs` | Configuration structs, hotkey persistence, profile export/import, Windows message broadcast bus (`RegisterWindowMessageW`), and Task Scheduler autostart XML. |
| `src/ecosystem.rs` | Cached native FFI wrappers (`OnceLock`) for `wlanapi.dll`, `setupapi.dll`, `BluetoothAPIs.dll`, LRCLIB synced lyrics client, and verified GitHub Releases self-updater. |
| `src/smtc.rs` | WinRT `GlobalSystemMediaTransportControlsSessionManager` bridge with UWP ghost-session filtering and RAII event token cleanup. |
| `src/win_utils.rs` | Per-Monitor DPI v2 helpers, multi-monitor resolution, `ComInitGuard`, `DirWatcherGuard` (`FILE_FLAG_OVERLAPPED`), `FrostedBackdrop` compositor, IEEE CRC-32, JSONC stripper, and `atomic_write_file`. |

---

## 3. Execution Models & Lifecycle

Modules can run either as:
- **Multi-Process Mode** (default): Launcher spawns `AetherSuite.exe --module <name>` processes. Each module acquires a named Win32 single-instance mutex (`MUTEX_*`).
- **Single-Process Mode**: Launcher spawns each enabled module on an isolated STA thread inside the Launcher process (`ComInitGuard::init_sta()`).

### Deterministic Teardown Invariants
Every module enforces the same shutdown sequence to guarantee zero thread/hook/COM leaks in `SingleProcessMode`:
1. `ACT_MODULE_QUIT` or `MSG_SUITE_QUIT_ALL` calls `DestroyWindow(hwnd)` (never bypassing `WM_DESTROY`).
2. `WM_DESTROY` unregisters hotkeys/hooks and invokes `PostQuitMessage(0)`.
3. After `GetMessageW` exits, the module clears global `*_ATOMIC` state, unhooks any `WH_*` / `HWINEVENTHOOK`, revokes OLE `IDropTarget` **before** `OleUninitialize()`, drops TLS `APP` (which signals `DirWatcherGuard` stop events and closes `mpsc` worker channels), and releases the single-instance mutex last.

---

## 4. Rendering Pipeline (`Direct2D` + `UpdateLayeredWindow`)

All transparent windows use `WS_EX_LAYERED` presented via `UpdateLayeredWindow` (`ULW_ALPHA`) from a 32-bit premultiplied ARGB (`32bpp PARGB`) DIB section (`LayeredSurface`).

- **Zero-Copy Bitmap Uploads**: `gdip::Bitmap` tracks an atomic `cache_id` (bumped on mutation). `D2dThreadCtx` caches `ID2D1Bitmap` instances up to 192 entries, uploading directly from locked GDI+ `scan0`/`stride` without intermediate heap copies.
- **Per-Monitor DPI v2**: All geometry and DirectWrite font sizes scale via `scale(px, dpi)` and respond to `WM_DPICHANGED` using the OS-suggested `RECT`.
- **Smooth Blur Dragging**: `FrostedBackdrop` pre-computes a blurred wallpaper/desktop snapshot so window drag frames composite the cached UI foreground over the shifted backdrop in `< 1 ms` with zero GDI+ redraws.

---

## 5. Open/Closed Extension Points

- **Quick Look / Fast Preview (`services/preview/`)**: New file formats are added by implementing `PreviewProvider` and registering it in `PreviewRegistry::with_default_providers()`. All preview generation runs asynchronously on `QuickLookWorker` with stale-request cancellation (`req_id`) and a bounded LRU page cache.
- **Control Center Sections (`modules/dashboard/sections/`)**: New dashboard cards implement the `DashboardSection` trait and participate automatically in dynamic height calculation, hit-testing, and Launcher block reordering.

---

## 6. Concurrency & Reliability Invariants

- **Atomic File Writes**: `atomic_write_file` writes to `<target>.<pid>.<seq>.tmp`, calls `sync_all()`, and atomically replaces the destination via `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` with sharing-violation retries. Corrupted JSON files are preserved as `*.corrupt.bak` before falling back to defaults.
- **Re-entrancy Protection**: `with_app` uses `RefCell::try_borrow_mut()`. All modal OS loops (`TrackPopupMenu`, `SHFileOperationW`, `IFileOpenDialog`, `IFileSaveDialog`, `ShowWindow(SW_MINIMIZE)`) are deferred and executed strictly after `with_app` releases its borrow.
- **Mouse Capture Ordering**: Every `WM_LBUTTONUP` handler commits drag/seek/slider state inside `with_app` **before** calling `ReleaseCapture()`, ensuring synchronous `WM_CAPTURECHANGED` notifications only cancel genuinely interrupted drags (e.g., `Alt+Tab` or UAC).
