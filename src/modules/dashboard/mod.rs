//! Aether Control Center module (`AetherSuite.exe --module dashboard`) — SOLID + Rust-MVVM.

pub mod model;
pub mod sections;
pub mod view;
pub mod viewmodel;
pub mod window;

pub use window::run;
