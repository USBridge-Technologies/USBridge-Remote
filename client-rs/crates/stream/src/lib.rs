//! Streams a GameStream host: the session, its input, and the native window
//! the video is drawn in. Decoding and drawing are the C code the Go client
//! uses as well; frames never pass through Rust or the UI toolkit.

#[cfg(windows)]
mod callbacks;
#[cfg(windows)]
mod ffi;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
mod session;
mod smoothing;
pub mod video;

#[cfg(windows)]
pub use session::{Event, KeyAction, MouseButton, Session, SessionConfig, StartError, VideoFormats, interrupt};
