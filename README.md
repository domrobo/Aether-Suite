# Aether Suite

<p align="center">
  <img src="./docs/images/aether-banner.svg" alt="Aether Suite for Windows 11" width="100%"/>
</p>

<p align="center">
  <a href="https://github.com/domrobo/Widgets/releases/latest"><img src="https://img.shields.io/github/v/release/domrobo/Widgets?color=f5a942&label=Release" alt="Release"/></a>
  <a href="https://github.com/domrobo/Widgets/releases"><img src="https://img.shields.io/github/downloads/domrobo/Widgets/total?color=4cc38a&label=Downloads" alt="Downloads"/></a>
  <a href="https://github.com/domrobo/Widgets"><img src="https://img.shields.io/badge/Windows-11%20x64-0078d4?logo=windows11&logoColor=white" alt="Windows 11"/></a>
  <a href="./Cargo.toml"><img src="https://img.shields.io/badge/Built%20with-Rust-dea584?logo=rust&logoColor=white" alt="Rust"/></a>
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-PolyForm%20Noncommercial%201.0-blue" alt="License"/></a>
</p>

**Aether Suite** is a lightweight desktop toolkit for Windows 11 written in Rust. It bundles **7 everyday desktop widgets and utilities** into a single ~2 MB executable with glass styling, 30 languages, and built-in updates.

---

## What's Included

- **Launcher (`Alt + A`)** — Enable or disable modules, switch between 6 themes (including automatic wallpaper colors), pick glass/opaque styles, customize hotkeys, and install updates in one click.
- **Aether Spotlight (`Alt + Space`)** — Instant search for apps and files with built-in **Fast Preview** (`Space`, `Ctrl + Space`, `F3`, or `◉`) for images, PDFs, Office documents, ZIP archives, code, and folders. Press `Tab` to send any file straight to Aether Pocket.
- **Desktop 2.0 (`Alt + ~`)** — Pull-down desktop overlay with grid or free placement, multi-select lasso, pinned favorites dock, inline rename (`F2`), and **Quick Look** (`Space`).
- **Control Center (`Alt + S`)** — Quick side panel with clock, 3-day weather, calendar, media controls, CPU/RAM/battery rings, volume & brightness sliders, Wi-Fi & Bluetooth device drawers (with battery %), and a local dev port manager.
- **Media Widget (`Alt + M`)** — Floating music player with album art, seek bar, mouse-wheel volume control, source switching, and live synced lyrics.
- **Aether Island (`Alt + I`)** — Minimal top pill that appears on track changes or Bluetooth events and auto-hides in fullscreen games and videos.
- **Aether Pocket (`Alt + P`)** — Left-edge drop shelf for collecting files and screenshots (`Ctrl + V`), dragging them into Telegram/Discord/browsers, and 1-click **ZIP**, **→ JPG**, or **NoEXIF** cleanup.
- **Theme Sync** — Optionally syncs your active theme colors to Windows, Windows Terminal, VS Code, Obsidian, Discord, and Firefox/Zen.

---

## Installation

### Option 1 — Download Release (Recommended)

1. Download **`AetherSuite-win64-portable.zip`** (or standalone **`AetherSuite.exe`**) from [GitHub Releases](https://github.com/domrobo/Widgets/releases/latest).
2. Extract the archive and choose how to run it:
   - **1-Click Install:** double-click **`Install-AetherSuite.cmd`** to install, create shortcuts, and enable startup automatically.
   - **Portable:** double-click **`AetherSuite.exe`** directly (settings are saved next to the file).
3. To update later, open the Launcher (`Alt + A`) → **Modules → Check for Updates → Update Now**.

### Option 2 — WinGet

```powershell
winget install domrobo.AetherSuite
```

---

## How to Use

Every shortcut below can be customized in the Launcher (`Alt + A`).

| Tool | Shortcut | Mouse / Extra Trigger |
| --- | --- | --- |
| **Launcher & Settings** | `Alt + A` | Click the tray icon or run `AetherSuite.exe` |
| **Aether Spotlight** | `Alt + Space` | `Space` / `F3` — Fast Preview · `Tab` — send to Pocket |
| **Desktop 2.0** | `Alt + ~` | Hover the top-center edge on an empty desktop · `Space` — Quick Look |
| **Control Center** | `Alt + S` | Hover the top-right screen corner |
| **Media Widget** | `Alt + M` | Toggle from Launcher or tray menu |
| **Aether Pocket** | `Alt + P` | Drag a file to the left screen edge |
| **Aether Island** | `Alt + I` | Appears automatically on track or Bluetooth changes |

---

## Build from Source

Requires Windows 11 x64, [Rust](https://rustup.rs/), and Visual Studio Build Tools.

```powershell
git clone https://github.com/domrobo/Widgets.git
cd Widgets
powershell -ExecutionPolicy Bypass -File .\scripts\build.ps1
```

---

## License

Licensed under the [PolyForm Noncommercial License 1.0.0](./LICENSE) (see [NOTICE](./NOTICE)).
See also: [Changelog](./CHANGELOG.md) · [Contributing](./CONTRIBUTING.md) · [Security](./SECURITY.md)
