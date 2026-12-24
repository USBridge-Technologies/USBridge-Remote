//! The window video is drawn in, above the app's own.

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub use android::{Overlay, hdr_supported};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Overlay, hdr_supported};
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{Overlay, hdr_supported};

/// In physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A part of the video window left out, so a menu below shows through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hole {
    pub area: Rect,
    pub radius: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Api {
    Vulkan,
    Direct3D11,
    /// Drawn by the CPU.
    Gdi,
    Metal,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    pub rendered: u64,
    pub submitted: u64,
    pub size: (u32, u32),
    /// The longest time between two frames since the last look.
    pub max_gap_ms: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Moved { x: i32, y: i32 },
    /// Buttons 1 to 3 are left, middle and right; 4 and 5 the wheel.
    Pressed { x: i32, y: i32, button: i32 },
    Released { x: i32, y: i32, button: i32 },
    KeyDown(i32),
    KeyUp(i32),
    FocusLost,
}

/// One renderer per platform draws with what the system does best and falls
/// back by itself; the decoder hands it frames directly.
pub trait VideoBackend {
    fn api(&self) -> Option<Api>;
    fn gpu(&self) -> String;
    fn place(&self, area: Rect);
    fn set_visible(&self, visible: bool);
    fn set_cursor_visible(&self, visible: bool);
    fn set_holes(&self, holes: &[Hole]);
    fn raise(&self);
    /// Fills gaps between late frames; see `smoothing`.
    fn set_smoothing(&self, on: bool);
    fn stats(&self) -> Stats;
    /// The next event the video window got in place of the app's.
    fn next_input(&self) -> Option<Input>;
    /// Draws a picture that did not come from the decoder.
    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool;
}

