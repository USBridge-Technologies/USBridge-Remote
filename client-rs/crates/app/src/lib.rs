//! The USBridge Remote client, as an app and as a page.

// A page uses less of what there is.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

pub mod app;
pub mod host;
mod model;
mod pages;
pub mod platform;
mod session;
mod tailnet;

pub use pages::{benchmark::fill as fill_benchmark, game::touched, host::fill as fill_host};

pub use usbridge_ui as ui;
