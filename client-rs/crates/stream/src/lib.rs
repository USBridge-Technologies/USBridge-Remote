//! Streams a GameStream host: the session, its input, and the native window
//! the video is drawn in. Decoding and drawing are the C code the Go client
//! uses as well; frames never pass through Rust or the UI toolkit.

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
mod callbacks;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
mod ffi;
pub mod input;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
mod recorder;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
mod sample;
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
mod session;
mod smoothing;
pub mod video;

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
pub use recorder::{Frame, Recorder, wall_clock};
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
pub use sample::{Sample, next_frame};
#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios"))]
pub use session::{Event, KeyAction, MouseButton, Network, Session, SessionConfig, StartError, VideoFormats, interrupt};
