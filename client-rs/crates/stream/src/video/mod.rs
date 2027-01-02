//! The window video is drawn in, above the app's own.

#[cfg(any(windows, target_os = "android", target_os = "macos", target_os = "ios", target_os = "linux"))]
mod shared;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(windows, target_os = "android", target_os = "linux"))]
mod vulkan;
#[cfg(any(test, target_os = "android", target_os = "ios"))]
mod arrow;
#[cfg(any(test, target_os = "android", target_os = "linux"))]
mod rows;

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
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "ios")]
pub use ios::{Overlay, hdr_supported, set_audio_session};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Overlay, hdr_supported};

#[cfg(target_arch = "wasm32")]
pub(crate) mod web;
#[cfg(target_arch = "wasm32")]
pub use web::{Overlay, hdr_supported};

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
    OpenGl,
    /// Whatever the browser draws with.
    Browser,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    pub rendered: u64,
    pub submitted: u64,
    pub size: (u32, u32),
    /// The longest time between two frames since the last look.
    pub max_gap_ms: f32,
    /// How long a frame takes from the decoder to the screen, lately; `None`
    /// where the renderer does not measure it.
    pub decode_ms: Option<f32>,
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

/// What is seen of the picture, where the renderer fits it by itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub zoom: f32,
    /// How far its middle is from that of the window, in physical pixels.
    pub pan: (f32, f32),
    /// A cursor to draw, at a place in parts of the whole frame.
    pub cursor: Option<(f32, f32)>,
}

/// Of a note over the picture, in its own pixels.
pub const NOTE_SIZE: (u32, u32) = (640, 400);

/// One renderer per platform draws with what the system does best and falls
/// back by itself; the decoder hands it frames directly.
pub trait VideoBackend {
    fn api(&self) -> Option<Api>;
    fn gpu(&self) -> String;
    fn place(&self, area: Rect);
    /// Pixels per unit of the desktop, for one that places windows in those.
    fn set_scale(&self, _scale: f32) {}
    fn set_visible(&self, visible: bool);
    fn set_cursor_visible(&self, visible: bool);
    fn set_holes(&self, holes: &[Hole]);
    fn raise(&self);
    /// Fills gaps between late frames; see `smoothing`.
    fn set_smoothing(&self, on: bool);
    fn stats(&self) -> Stats;
    /// Whether the mouse over the picture is the video window's, and not the
    /// app's as if there were none.
    fn takes_pointer(&self) -> bool {
        true
    }
    /// Shows only a part of each frame: where it begins and its size, in parts
    /// of the frame. Returns whether the renderer does that; it then also fits
    /// the picture into the window by itself, and takes a `Look`.
    fn cut(&self, _part: [f32; 4]) -> bool {
        false
    }
    fn set_look(&self, _look: Look) {}
    /// The next event the video window got in place of the app's.
    fn next_input(&self) -> Option<Input>;
    /// Draws `NOTE_SIZE` pixels of RGBA in the bottom right corner of the
    /// picture, or no longer.
    fn set_note(&self, note: Option<&[u8]>, scale: f32);
    /// Draws RGBA pixels, clear or solid, over the whole picture, or no longer.
    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>);
    /// Draws a picture that did not come from the decoder.
    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool;
}

