//! The USBridge Remote desktop client.

pub mod app;
mod model;
mod pages;
mod session;
mod tailnet;

pub mod ui {
    slint::include_modules!();
}
