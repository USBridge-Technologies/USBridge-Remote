use std::ffi::{CStr, c_int};

use super::{Api, Hole, Input, Rect, Stats, VideoBackend, apple, shared::{Claim, flat, gpu_name, picture, pointer, whole}};
use crate::ffi;

/// Compiled when first needed; the renderer keeps a copy.
const FSR_SHADER: &CStr = {
    const SOURCE: &str = concat!(include_str!("../../../../../client/internal/service/fsr/fsr_metal.metal"), "\0");
    match CStr::from_bytes_with_nul(SOURCE.as_bytes()) {
        Ok(source) => source,
        Err(_) => panic!("the shader has no NUL inside"),
    }
};

/// A Metal layer in a view over the app's own, as the Go client draws.
pub struct Overlay {
    view: usize,
    _claim: Claim,
}

impl Overlay {
    /// A view over `area` of `parent`, an `NSView` of this process.
    pub fn new(parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        let claim = Claim::new()?;
        // SAFETY: a bad view makes it fail; the claim keeps others out.
        if unsafe { ffi::us_mac_video_create(parent, area.x, area.y, area.width, area.height, FSR_SHADER.as_ptr()) } == 0 {
            return None;
        }
        Some(Self { view: parent, _claim: claim })
    }
}

/// VideoToolbox decodes HEVC Main10 and Core Animation shows it with EDR.
pub fn hdr_supported() -> bool {
    true
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: created, and only once.
        unsafe {
            ffi::us_mac_video_stop_events();
            ffi::metal_video_destroy();
        }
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
        unsafe { ffi::us_mac_video_place(self.view, area.x, area.y, area.width, area.height) };
    }

    fn set_visible(&self, visible: bool) {
        unsafe { ffi::metal_video_set_hidden((!visible).into()) };
    }

    fn set_cursor_visible(&self, visible: bool) {
        unsafe { ffi::metal_video_set_hide_cursor((!visible).into()) };
    }

    fn set_holes(&self, holes: &[Hole]) {
        let holes = flat(holes);
        unsafe { ffi::us_mac_video_set_holes(holes.as_ptr().cast(), holes.len() as c_int) };
    }

    /// It stays above the app's view by itself.
    fn raise(&self) {}

    /// The renderer shows each frame as it comes.
    fn set_smoothing(&self, _on: bool) {}

    fn stats(&self) -> Stats {
        let rendered = unsafe { ffi::metal_video_rendered_count() }.try_into().unwrap_or(0);
        let decode_ms = (unsafe { ffi::metal_video_decode_ms_available() } != 0).then(|| unsafe { ffi::metal_video_last_decode_ms() } as f32);
        Stats { rendered, submitted: rendered, decode_ms, ..Stats::default() }
    }

    fn next_input(&self) -> Option<Input> {
        let (mut kind, mut x, mut y, mut button) = (0, 0, 0, 0);
        if unsafe { ffi::us_mac_video_next_event(&mut kind, &mut x, &mut y, &mut button) } == 0 {
            return None;
        }
        pointer(kind, x, y, button)
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        apple::set_note(note, scale);
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        match whole(marks) {
            Some((pixels, width, height)) => unsafe { ffi::metal_video_set_overlay(pixels.as_ptr(), width, height, width * 4) },
            None => unsafe { ffi::metal_video_clear_overlay() },
        }
    }

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let Some((width, height, stride)) = picture(rgba, width, height) else { return false };
        unsafe { ffi::us_mac_video_show(rgba.as_ptr(), width, height, stride) != 0 }
    }
}
