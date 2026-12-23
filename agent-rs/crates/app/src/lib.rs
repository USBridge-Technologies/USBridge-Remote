//! The window of the USBridge agent. The work is done by the agent's engine,
//! which keeps running without the window.

pub mod app;
pub mod kept;
pub mod local;
pub mod logs;
mod pages;
pub mod scale;
pub mod show;
pub mod single;
pub mod snapshot;
pub mod tray;
pub mod words;

pub mod ui {
    slint::include_modules!();
}
