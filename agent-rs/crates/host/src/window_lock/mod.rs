//! Keeps whoever controls this computer remotely from clicking and typing in
//! the agent's window, while a real mouse and keyboard work as always.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(windows)]
use windows as system;

/// Call it on the thread of the window. It may be called again and again.
pub use system::set;

/// Where the window has to tell what happens to it. Wayland tells nobody else.
#[cfg(target_os = "linux")]
pub use linux::{focused, under_pointer};
