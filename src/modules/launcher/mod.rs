//! Aether Suite Launcher & Settings Hub (`AetherSuite.exe`) — MVVM Architecture.
//!
//! - `model`: Pure data structures (`HitId`, `HitZone`, `DragSlider`, `LauncherState`).
//! - `viewmodel`: Pure Rust unidirectional state & command engine (zero Win32/GDI+ dependencies),
//!   including tab navigation, hotkey recording/validation, dashboard block builder,
//!   slider calculations, and `ConfigRepository`-backed profile export/import.
//! - `view`: Liquid Glass / Aether Eclipse GDI+ renderer for sidebar, header, and all 4 tabs.
//! - `window`: Thin Win32 message loop, tray icon, global hotkey host, and effect executor.

pub mod anim;
pub mod model;
pub mod viewmodel;
mod view;
mod window;

pub use window::run_launcher;
