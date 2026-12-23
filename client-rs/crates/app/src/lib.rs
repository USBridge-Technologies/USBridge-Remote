//! The USBridge Remote desktop client.

pub mod app;
mod model;
mod pages;

pub mod ui {
    slint::include_modules!();
}
