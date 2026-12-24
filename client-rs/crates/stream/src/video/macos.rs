use std::{ffi::{CStr, c_int}, sync::atomic::{AtomicBool, Ordering}};

use super::{Api, Hole, Input, NOTE_SIZE, Rect, Stats, VideoBackend, whole};
use crate::ffi;

/// The renderer keeps its view in globals.
static IN_USE: AtomicBool = AtomicBool::new(false);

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
}

impl Overlay {
    /// A view over `area` of `parent`, an `NSView` of this process.
    pub fn new(parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        if IN_USE.swap(true, Ordering::AcqRel) {
            return None;
        }
        // SAFETY: a bad view makes it fail; IN_USE keeps others out.
        if unsafe { ffi::us_mac_video_create(parent, area.x, area.y, area.width, area.height, FSR_SHADER.as_ptr()) } == 0 {
            IN_USE.store(false, Ordering::Release);
            return None;
        }
        Some(Self { view: parent })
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
        IN_USE.store(false, Ordering::Release);
    }
}

// SAFETY, for every call: these are safe from any thread while the view
// exists, which is as long as `self`; the renderer goes to the main thread.
impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        Some(Api::Metal)
    }

    fn gpu(&self) -> String {
        let mut name = [0; 256];
        unsafe {
            ffi::metal_video_get_gpu_name(name.as_mut_ptr(), name.len() as c_int);
            CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned()
        }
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
        let flat: Vec<[c_int; 5]> = holes.iter().map(|h| [h.area.x, h.area.y, h.area.width, h.area.height, h.radius]).collect();
        unsafe { ffi::us_mac_video_set_holes(flat.as_ptr().cast(), flat.len() as c_int) };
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
        match kind {
            1 => Some(Input::Moved { x, y }),
            2 => Some(Input::Pressed { x, y, button }),
            3 => Some(Input::Released { x, y, button }),
            _ => None,
        }
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        let whole = (NOTE_SIZE.0 * NOTE_SIZE.1 * 4) as usize;
        let Some(note) = note.filter(|n| n.len() == whole) else { return unsafe { ffi::metal_video_clear_hud_overlay() } };
        // Core Graphics wants the colours multiplied by the opacity.
        let through = |c: u8, a: u8| (u16::from(c) * u16::from(a) / 255) as u8;
        let note: Vec<u8> = note.as_chunks().0.iter().flat_map(|[r, g, b, a]| [through(*r, *a), through(*g, *a), through(*b, *a), *a]).collect();
        let (width, height) = (NOTE_SIZE.0 as c_int, NOTE_SIZE.1 as c_int);
        unsafe {
            ffi::metal_video_set_hud_overlay(note.as_ptr(), width, height, width * 4);
            ffi::metal_video_set_hud_scale(scale);
        }
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        match whole(marks) {
            Some((pixels, width, height)) => unsafe { ffi::metal_video_set_overlay(pixels.as_ptr(), width, height, width * 4) },
            None => unsafe { ffi::metal_video_clear_overlay() },
        }
    }

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let stride = width as usize * 4;
        if width == 0 || height == 0 || rgba.len() < stride * height as usize {
            return false;
        }
        let (Ok(width), Ok(height), Ok(stride)) = (width.try_into(), height.try_into(), stride.try_into()) else { return false };
        unsafe { ffi::us_mac_video_show(rgba.as_ptr(), width, height, stride) != 0 }
    }
}
