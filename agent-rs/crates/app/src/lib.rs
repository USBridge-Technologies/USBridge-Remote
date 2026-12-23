//! The window of the USBridge agent. The work is done by the agent's engine,
//! which keeps running without the window.

pub mod app;
mod pages;
mod remote_lock;
pub mod show;
pub mod snapshot;

pub mod ui {
    slint::include_modules!();
}
