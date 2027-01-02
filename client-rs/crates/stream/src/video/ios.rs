use std::ffi::c_int;

use super::{Api, Hole, Input, Look, Rect, Stats, VideoBackend, apple, arrow::{CURSOR_SCALE, arrow}, shared::{Claim, flat, gpu_name, picture}};
use crate::ffi;

/// A view over the app's window, as the Go client draws: VideoToolbox decodes
/// into IOSurfaces that Core Animation shows without a copy.
pub struct Overlay {
    _claim: Claim,
}

impl Overlay {
    /// Over `area` of the app's window; the renderer finds the window itself.
    pub fn new(_parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        let claim = Claim::new()?;
        // SAFETY: the claim keeps others out; it goes to the main thread itself.
        if unsafe { ffi::us_ios_video_create(area.x, area.y, area.width, area.height) } == 0 {
            return None;
        }
        // It shows three pixels of these in a point, on any screen.
        let (mut pixels, width, height) = arrow(3.0 * CURSOR_SCALE);
        unsafe { ffi::metal_video_set_cursor_image(pixels.as_mut_ptr(), width as c_int, height as c_int) };
        Some(Self { _claim: claim })
    }
}

/// Phones decode HEVC Main10, but the renderer shows SDR.
pub fn hdr_supported() -> bool {
    false
}

/// Sound plays with the ringer off. Once, at start.
pub fn set_audio_session() {
    // SAFETY: the system's own session.
    unsafe { ffi::us_ios_audio_session() };
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: created, and only once.
        unsafe { ffi::us_ios_video_destroy() };
    }
}

// SAFETY, for every call: these are safe from any thread while the view
// exists, which is as long as `self`; the renderer goes to the main thread.
impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        Some(Api::Metal)
    }

    fn gpu(&self) -> String {
        unsafe { gpu_name(ffi::metal_video_get_gpu_name) }
    }

    fn place(&self, area: Rect) {
        unsafe { ffi::us_ios_video_place(area.x, area.y, area.width, area.height) };
    }

    fn cut(&self, [x, y, width, height]: [f32; 4]) -> bool {
        unsafe { ffi::us_ios_video_cut(x, y, width, height) };
        true
    }

    fn set_look(&self, Look { zoom, pan, cursor }: Look) {
        let (x, y) = cursor.unwrap_or_default();
        unsafe { ffi::us_ios_video_look(zoom, pan.0, pan.1, x, y, cursor.is_some().into()) };
    }

    fn set_visible(&self, visible: bool) {
        unsafe { ffi::us_ios_video_hide((!visible).into()) };
    }

    /// Its cursor is part of the look.
    fn set_cursor_visible(&self, _visible: bool) {}

    fn set_holes(&self, holes: &[Hole]) {
        let holes = flat(holes);
        unsafe { ffi::us_ios_video_set_holes(holes.as_ptr().cast(), holes.len() as c_int) };
    }

    /// It stays above the app's view by itself.
    fn raise(&self) {}

    /// The renderer shows each frame as it comes.
    fn set_smoothing(&self, _on: bool) {}

    fn stats(&self) -> Stats {
        let rendered = unsafe { ffi::us_ios_video_rendered() }.try_into().unwrap_or(0);
        let decode_ms = Some(unsafe { ffi::metal_video_last_decode_ms() } as f32);
        let max_gap_ms = unsafe { ffi::us_ios_video_max_gap_ms() } as f32;
        Stats { rendered, submitted: rendered, max_gap_ms, decode_ms, ..Stats::default() }
    }

    /// Touches reach the app's own view, under the picture.
    fn next_input(&self) -> Option<Input> {
        None
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        apple::set_note(note, scale);
    }

    /// The renderer of phones draws no marks over the picture yet.
    fn set_marks(&self, _marks: Option<(&[u8], u32, u32)>) {}

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let Some((width, height, stride)) = picture(rgba, width, height) else { return false };
        unsafe { ffi::us_ios_video_show(rgba.as_ptr(), width, height, stride) != 0 }
    }
}
