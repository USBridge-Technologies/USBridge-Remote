//! The USBridge Remote desktop client.

pub mod app;
pub mod host;
mod model;
mod pages;
pub mod platform;
mod session;
mod tailnet;

pub use pages::{benchmark::fill as fill_benchmark, game::touched, host::fill as fill_host};

pub mod ui {
    slint::include_modules!();
}
