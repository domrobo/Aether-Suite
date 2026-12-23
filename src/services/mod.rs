//! Domain services decoupled from UI window procedures (SOLID — SRP / OCP / DIP).

pub mod explorer_sync;
pub mod ole_drop;
pub mod preview;
pub mod theme_sync;
pub mod wallpaper_sync;

pub use crate::ecosystem;
pub use crate::sys_controls;
