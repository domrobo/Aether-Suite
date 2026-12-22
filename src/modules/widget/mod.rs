//! Aether Media Widget module (`AetherSuite.exe --module widget`) — SOLID + Rust-MVVM.

pub mod model;
pub mod view;
pub mod viewmodel;
pub mod window;

pub use window::run;
