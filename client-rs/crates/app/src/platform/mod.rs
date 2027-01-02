//! What the app asks of the system it runs on, the same on each.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::*;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "ios")]
pub use ios::*;
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
mod camera;
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
mod desktop;
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub use desktop::*;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod qr;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod phone;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use phone::*;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod touch_layer;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use touch_layer::*;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::*;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod game_layer;
#[cfg(not(target_os = "android"))]
mod keys;
#[cfg(not(target_os = "android"))]
mod shortcuts;
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub mod placement;

pub mod wifi;

/// Opens a page to sign in on. Only phones have to do more than that.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use open_url as open_sign_in;

/// The user signed in on that page.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub fn come_back() {}

/// Something is streamed, or no longer. Only Android stops an app otherwise
/// that is not on the screen.
#[cfg(not(target_os = "android"))]
pub fn keep_streaming(_on: bool) {}

/// A phone or a tablet: held in the hands, without a keyboard.
pub const HANDHELD: bool = cfg!(any(target_os = "android", target_os = "ios"));

/// A page of a browser.
pub const IN_BROWSER: bool = cfg!(target_arch = "wasm32");

/// May say where licenses are bought. The App Store and Google Play do not let an
/// app lead to a purchase outside of them, so there it only says what Pro does.
pub const SELLS: bool = !HANDHELD;

/// What the camera sees.
pub type Picture = slint::SharedPixelBuffer<slint::Rgb8Pixel>;

/// What a session wants to know of its window.
pub enum WindowEvent {
    /// A Windows virtual-key code, if the key has one, and what it writes
    /// here: nothing yet, for an accent that waits for its letter.
    Key { key: Option<u8>, text: Option<String>, pressed: bool },
    FocusLost,
    /// The keys the desktop acts on are only held on to meanwhile.
    #[cfg(target_os = "linux")]
    FocusGained,
    /// One of several fingers, at a place in physical pixels.
    #[cfg(not(target_os = "android"))]
    Touch { finger: i32, phase: usbridge_core::game::Phase, at: (f32, f32) },
    Rescaled,
    /// Moved, or of another size.
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    Placed,
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    Closing,
}
