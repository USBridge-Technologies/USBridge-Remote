//! What the app asks of the system it runs on, the same on each.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::*;

/// What a session wants to know of its window.
pub enum WindowEvent {
    /// A Windows virtual-key code, if the key has one.
    Key { key: Option<u8>, pressed: bool },
    FocusLost,
    Rescaled,
}
