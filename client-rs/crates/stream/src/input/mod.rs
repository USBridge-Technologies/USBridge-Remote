//! Input the video window cannot get by itself: raw mouse movement for games,
//! and the keys the system acts on.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{KeyGrab, MouseCapture};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{KeyGrab, MouseCapture};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{KeyGrab, MouseCapture};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Moved { dx: i32, dy: i32 },
    /// Numbered as `MouseButton`.
    Button { button: i32, pressed: bool },
    /// Whole clicks of the wheel; up and right are positive.
    Scrolled { vertical: i32, horizontal: i32 },
}
