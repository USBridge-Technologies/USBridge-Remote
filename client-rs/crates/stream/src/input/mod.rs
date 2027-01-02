//! Input the video window cannot get by itself: raw mouse movement for games,
//! and the keys the system acts on.

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod mouse;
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

#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{KeyGrab, MouseCapture};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Moved { dx: i32, dy: i32 },
    /// Numbered as `MouseButton`.
    Button { button: i32, pressed: bool },
    /// Whole clicks of the wheel; up and right are positive.
    Scrolled { vertical: i32, horizontal: i32 },
    /// The browser gave the mouse back to its user, who pressed Esc.
    #[cfg(target_arch = "wasm32")]
    Lost,
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
