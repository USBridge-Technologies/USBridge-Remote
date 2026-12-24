//! Streams a GameStream host: the session, its input, and the native window
//! the video is drawn in. Decoding and drawing are the C code the Go client
//! uses as well; frames never pass through Rust or the UI toolkit.

#[cfg(any(windows, target_os = "android", target_os = "macos"))]
mod callbacks;
#[cfg(any(windows, target_os = "android", target_os = "macos"))]
mod ffi;
pub mod input;
#[cfg(any(windows, target_os = "android", target_os = "macos"))]
mod session;
mod smoothing;
pub mod video;

#[cfg(any(windows, target_os = "android", target_os = "macos"))]
pub use session::{Event, KeyAction, MouseButton, Session, SessionConfig, StartError, VideoFormats, interrupt};
