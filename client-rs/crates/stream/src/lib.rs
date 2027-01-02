//! Streams a GameStream host: the session, its input, and the native window
//! the video is drawn in. Decoding and drawing are the C code the Go client
//! uses as well; frames never pass through Rust or the UI toolkit. In a
//! browser both are its own, driven by the player of the Go client.

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod callbacks;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod ffi;
pub mod input;
#[cfg(any(target_arch = "wasm32", test))]
mod packets;
pub mod pads;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod recorder;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod sample;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod session;
#[cfg(not(target_arch = "wasm32"))]
mod smoothing;
pub mod uplink;
pub mod video;
#[cfg(target_arch = "wasm32")]
mod web;
mod words;

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub use recorder::{Frame, Recorder, wall_clock};
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub use sample::{Sample, next_frame};
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub use session::{Session, SessionConfig, StartError, interrupt};
#[cfg(target_arch = "wasm32")]
pub use web::{Channel, Line, Sample, Session, SessionConfig, StartError, Way, has_web_transport, interrupt, next_frame};
pub use words::{Event, KeyAction, MouseButton, Network, RawHid, VideoFormats};

/// The app's window, as the system knows it.
#[cfg(not(target_os = "linux"))]
pub type Window = usize;

/// The app's window, as the system knows it: pointers, and the number of a
/// window on X11.
#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    X11 { display: usize, window: usize },
    Wayland { display: usize, surface: usize },
}
