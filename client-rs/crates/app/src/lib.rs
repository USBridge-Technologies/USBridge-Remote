//! The USBridge Remote desktop client.

pub mod app;
pub mod host;
mod model;
mod pages;
pub mod platform;
mod session;
mod tailnet;

pub mod ui {
    slint::include_modules!();
}
