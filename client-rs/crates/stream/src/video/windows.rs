use std::ffi::c_int;

use super::{Api, Hole, Input, Rect, Stats, VideoBackend, shared::{Claim, flat, gpu_name, picture, pointer}, vulkan};
use crate::ffi;

/// Vulkan, or Direct3D 11 or GDI where that does not work.
pub struct Overlay {
    _claim: Claim,
}

impl Overlay {
    /// A window over `area` of `parent`, an `HWND` of this process.
    pub fn new(parent: usize, area: Rect, vsync: bool) -> Option<Self> {
        // SAFETY: a bad handle makes it fail; the claim keeps others out.
        Self::create(|| unsafe { ffi::vk_video_create(parent, area.x, area.y, area.width, area.height, vsync.into()) })
    }

    /// Covers the whole monitor `near` is on, and takes the keyboard too.
    pub fn fullscreen(near: usize, vsync: bool) -> Option<Self> {
        // SAFETY: as above.
        Self::create(|| unsafe { ffi::vk_video_create_standalone(near, vsync.into()) })
    }

    fn create(create: impl FnOnce() -> c_int) -> Option<Self> {
        let claim = Claim::new()?;
        (create() != 0).then(|| Self { _claim: claim })
    }
}

/// Whether a screen shows HDR right now, and the decoder takes it.
pub fn hdr_supported() -> bool {
    // SAFETY: both only ask the system.
    unsafe { ffi::win_hdr_output_active() != 0 && ffi::d3dx_hevc_main10_supported() != 0 }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: created, and only once.
        unsafe { ffi::vk_video_destroy() };
    }
}

// SAFETY, for every call: these are safe from any thread while the window
// exists, which is as long as `self`.
impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        match unsafe { ffi::vk_video_backend() } {
            0 => Some(Api::Vulkan),
            1 => Some(Api::Direct3D11),
            2 => Some(Api::Gdi),
            _ => None,
        }
    }

    fn gpu(&self) -> String {
        unsafe { gpu_name(ffi::vk_video_get_gpu_name) }
    }

    fn place(&self, area: Rect) {
        unsafe { ffi::vk_video_update_frame(area.x, area.y, area.width, area.height) };
    }

    fn set_visible(&self, visible: bool) {
        unsafe { ffi::vk_video_set_hidden((!visible).into()) };
    }

    fn set_cursor_visible(&self, visible: bool) {
        unsafe { ffi::vk_video_set_hide_cursor((!visible).into()) };
    }

    fn set_holes(&self, holes: &[Hole]) {
        let holes = flat(holes);
        unsafe { ffi::vk_video_set_holes(holes.as_ptr().cast(), holes.len() as c_int) };
    }

    fn raise(&self) {
        unsafe { ffi::vk_video_bring_to_top() };
    }

    fn set_smoothing(&self, on: bool) {
        unsafe { ffi::vk_video_set_concealment_enabled(on.into()) };
    }

    fn stats(&self) -> Stats {
        let (mut rendered, mut submitted, mut fps, mut ready, mut first, mut width, mut height, mut gap) = (0, 0, 0.0, 0, 0, 0, 0, 0.0);
        // Its frame rate is up to five seconds old, so callers count frames.
        unsafe { ffi::vk_video_get_stats(&mut rendered, &mut submitted, &mut fps, &mut ready, &mut first, &mut width, &mut height, &mut gap) };
        Stats {
            rendered: rendered.try_into().unwrap_or(0),
            submitted: submitted.try_into().unwrap_or(0),
            size: (width.try_into().unwrap_or(0), height.try_into().unwrap_or(0)),
            max_gap_ms: gap,
            decode_ms: Some(unsafe { ffi::win_get_last_decode_ms() } as f32),
        }
    }

    fn next_input(&self) -> Option<Input> {
        let (mut kind, mut x, mut y, mut button) = (0, 0, 0, 0);
        if unsafe { ffi::vk_video_next_event(&mut kind, &mut x, &mut y, &mut button) } != 0 {
            return pointer(kind, x, y, button);
        }
        if unsafe { ffi::vk_video_next_key_event(&mut kind, &mut x) } == 0 {
            return None;
        }
        match kind {
            1 => Some(Input::KeyDown(x)),
            2 => Some(Input::KeyUp(x)),
            3 => Some(Input::FocusLost),
            _ => None,
        }
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        vulkan::set_note(note, scale);
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        vulkan::set_marks(marks);
    }

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let Some((width, height, stride)) = picture(rgba, width, height) else { return false };
        unsafe { ffi::vk_video_try_submit(rgba.as_mut_ptr(), width, height, stride) != 0 }
    }
}
