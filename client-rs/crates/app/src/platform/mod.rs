//! What the app asks of the system it runs on, the same on each.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;
#[cfg(not(target_os = "android"))]
mod camera;
#[cfg(not(target_os = "android"))]
mod desktop;
#[cfg(not(target_os = "android"))]
pub use desktop::*;
#[cfg(not(target_os = "android"))]
pub mod placement;

pub mod wifi;

/// What the camera sees.
pub type Picture = slint::SharedPixelBuffer<slint::Rgb8Pixel>;

/// What a session wants to know of its window.
pub enum WindowEvent {
    /// A Windows virtual-key code, if the key has one, and what it writes
    /// here: nothing yet, for an accent that waits for its letter.
    Key { key: Option<u8>, text: Option<String>, pressed: bool },
    FocusLost,
    Rescaled,
    /// Moved, or of another size.
    #[cfg(not(target_os = "android"))]
    Placed,
    #[cfg(not(target_os = "android"))]
    Closing,
}
