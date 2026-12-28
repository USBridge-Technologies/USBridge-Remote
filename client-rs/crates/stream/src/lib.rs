//! Streams a GameStream host: the session, its input, and the native window
//! the video is drawn in. Decoding and drawing are the C code the Go client
//! uses as well; frames never pass through Rust or the UI toolkit.

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod callbacks;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod ffi;
pub mod input;
pub mod pads;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod recorder;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod sample;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod session;
mod smoothing;
pub mod uplink;
pub mod video;

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub use recorder::{Frame, Recorder, wall_clock};
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub use sample::{Sample, next_frame};
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
pub use session::{Event, KeyAction, MouseButton, Network, RawHid, Session, SessionConfig, StartError, VideoFormats, interrupt};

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
