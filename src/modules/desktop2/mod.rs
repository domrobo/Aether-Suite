//! Desktop 2.0 module (`AetherSuite.exe --module desktop2`) — SOLID + Rust-MVVM.

pub mod grid;
pub mod menu;
pub mod model;
pub mod quick_look_view;
pub mod view;
pub mod viewmodel;
pub mod window;

pub use window::run;
