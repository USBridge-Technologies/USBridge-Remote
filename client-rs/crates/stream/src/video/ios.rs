use std::{ffi::{CStr, c_int}, sync::atomic::{AtomicBool, Ordering}};

use super::{Api, Hole, Input, NOTE_SIZE, Rect, Stats, VideoBackend};
use crate::ffi;

/// The renderer keeps its view in globals.
static IN_USE: AtomicBool = AtomicBool::new(false);

/// A view over the app's window, as the Go client draws: VideoToolbox decodes
/// into IOSurfaces that Core Animation shows without a copy.
pub struct Overlay(());

impl Overlay {
    /// Over `area` of the app's window; the renderer finds the window itself.
    pub fn new(_parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        if IN_USE.swap(true, Ordering::AcqRel) {
            return None;
        }
        // SAFETY: IN_USE keeps others out; it goes to the main thread itself.
        if unsafe { ffi::us_ios_video_create(area.x, area.y, area.width, area.height) } == 0 {
            IN_USE.store(false, Ordering::Release);
            return None;
        }
        Some(Self(()))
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
        unsafe { ffi::us_ios_video_place(area.x, area.y, area.width, area.height) };
    }

    fn set_visible(&self, visible: bool) {
        unsafe { ffi::metal_video_set_hidden((!visible).into()) };
    }

    /// A phone has no cursor of its own to hide.
    fn set_cursor_visible(&self, _visible: bool) {}

    fn set_holes(&self, holes: &[Hole]) {
        let flat: Vec<[c_int; 5]> = holes.iter().map(|h| [h.area.x, h.area.y, h.area.width, h.area.height, h.radius]).collect();
        unsafe { ffi::us_ios_video_set_holes(flat.as_ptr().cast(), flat.len() as c_int) };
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

    /// The renderer of phones draws no marks over the picture yet.
    fn set_marks(&self, _marks: Option<(&[u8], u32, u32)>) {}

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let stride = width as usize * 4;
        if width == 0 || height == 0 || rgba.len() < stride * height as usize {
            return false;
        }
        let (Ok(width), Ok(height), Ok(stride)) = (width.try_into(), height.try_into(), stride.try_into()) else { return false };
        unsafe { ffi::us_ios_video_show(rgba.as_ptr(), width, height, stride) != 0 }
    }
}
