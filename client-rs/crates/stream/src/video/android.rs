use std::{ffi::{c_int, c_void}, sync::atomic::{AtomicU32, Ordering}};

use super::{Api, Hole, Input, Look, Rect, Stats, VideoBackend, arrow::arrow, rows::rows, shared::{Claim, gpu_name, picture}, vulkan};
use crate::ffi;

/// What it takes, in rectangles.
const MOST_HOLES: usize = 512;

/// Tells the C code where Java is. Its classes are the Go client's
/// VulkanOverlayBridge and VideoSurfaceBridge.
///
/// # Safety
/// `vm` is a `JavaVM*`, `activity` a global reference to the activity.
pub unsafe fn attach(vm: *mut c_void, activity: *mut c_void) {
    // SAFETY: as promised by the caller.
    unsafe {
        ffi::android_vk_set_jvm(vm, activity);
        ffi::android_gl_set_jvm(vm, activity);
    }
}

/// Called by Java when the display refreshes.
///
/// # Safety
/// Only Java calls it.
#[unsafe(no_mangle)]
unsafe extern "C" fn Java_io_usbridge_client_PhaseBridge_onVsync(env: *mut c_void, class: *mut c_void, time_ns: i64, period_ns: i64) -> i32 {
    // SAFETY: passes on what Java gave.
    unsafe { ffi::us_on_vsync(env, class, time_ns, period_ns) }
}

/// Of the cursor, for each pixel of a logical one.
const CURSOR_SCALE: f32 = 0.7;

/// A `SurfaceView` over the app, drawn with Vulkan or by the decoder itself.
pub struct Overlay {
    _claim: Claim,
    /// Of the cursor it has now.
    scale: AtomicU32,
}

impl Overlay {
    /// The activity is the only parent there is. Waits for the UI thread of
    /// Java, which is another one than the app's.
    pub fn new(_parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        let claim = Claim::new()?;
        // SAFETY: the claim keeps others out.
        if unsafe { ffi::android_vk_create(area.x, area.y, area.width, area.height) } == 0 {
            return None;
        }
        Some(Self { _claim: claim, scale: AtomicU32::new(0) })
    }
}

/// Whether the display shows HDR10, and a hardware decoder takes it.
pub fn hdr_supported() -> bool {
    // SAFETY: only asks Java.
    unsafe { ffi::android_hdr_display_supported() != 0 }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: created, and only once.
        unsafe { ffi::android_vk_destroy() };
    }
}

// SAFETY, for every call: these are safe from any thread while the surface
// exists, which is as long as `self`.
impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        Some(Api::Vulkan)
    }

    fn gpu(&self) -> String {
        unsafe { gpu_name(ffi::android_vk_get_gpu_name) }
    }

    fn place(&self, area: Rect) {
        unsafe { ffi::android_vk_update_rect(area.x, area.y, area.width, area.height) };
    }

    fn set_scale(&self, scale: f32) {
        if self.scale.swap(scale.to_bits(), Ordering::Relaxed) != scale.to_bits() {
            let (pixels, width, height) = arrow((scale * CURSOR_SCALE).max(1.0));
            unsafe { ffi::android_vk_set_cursor_pixels(pixels.as_ptr(), width as c_int, height as c_int) };
        }
    }

    fn cut(&self, [x, y, width, height]: [f32; 4]) -> bool {
        unsafe { ffi::vk_video_set_content_crop(x, y, width, height) };
        true
    }

    fn set_look(&self, Look { zoom, pan, cursor }: Look) {
        let (x, y) = cursor.unwrap_or_default();
        unsafe { ffi::android_vk_set_viewport_and_cursor(0.0, 0.0, 1.0, 1.0, x, y, cursor.is_some().into(), pan.0, pan.1, zoom) };
    }

    fn set_visible(&self, visible: bool) {
        unsafe { ffi::android_vk_set_hidden((!visible).into()) };
    }

    /// Its cursor is part of the look.
    fn set_cursor_visible(&self, _visible: bool) {}

    fn set_holes(&self, holes: &[Hole]) {
        let flat = rows(holes, MOST_HOLES);
        unsafe { ffi::android_vk_set_holes(flat.as_ptr().cast(), flat.len() as c_int) };
    }

    /// It always is on top.
    fn raise(&self) {}

    /// Late frames are evened out by the playout buffer here.
    fn set_smoothing(&self, _on: bool) {}

    fn stats(&self) -> Stats {
        let (mut fps, mut ready, mut rendered, mut submitted) = (0.0, 0, 0, 0);
        unsafe { ffi::android_vk_get_stats(&mut fps, &mut ready, &mut rendered, &mut submitted) };
        Stats { rendered: rendered.try_into().unwrap_or(0), submitted: submitted.try_into().unwrap_or(0), ..Stats::default() }
    }

    /// Touches go to the app, below it.
    fn next_input(&self) -> Option<Input> {
        None
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        vulkan::set_note(note, scale);
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        vulkan::set_marks(marks);
    }

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let Some((width, height, stride)) = picture(rgba, width, height) else { return false };
        unsafe { ffi::android_vk_try_submit(rgba.as_mut_ptr(), width, height, stride) != 0 }
    }
}
