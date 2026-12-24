use std::{ffi::{CStr, c_int, c_void}, sync::atomic::{AtomicBool, Ordering}};

use super::{Api, Hole, Input, NOTE_SIZE, Rect, Stats, VideoBackend, whole};
use crate::ffi;

/// The renderer keeps its surface in globals.
static IN_USE: AtomicBool = AtomicBool::new(false);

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

/// A `SurfaceView` over the app, drawn with Vulkan or by the decoder itself.
pub struct Overlay(());

impl Overlay {
    /// The activity is the only parent there is. Waits for the UI thread of
    /// Java, which is another one than the app's.
    pub fn new(_parent: usize, area: Rect, _vsync: bool) -> Option<Self> {
        if IN_USE.swap(true, Ordering::AcqRel) {
            return None;
        }
        // SAFETY: IN_USE keeps others out.
        if unsafe { ffi::android_vk_create(area.x, area.y, area.width, area.height) } == 0 {
            IN_USE.store(false, Ordering::Release);
            return None;
        }
        Some(Self(()))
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
        IN_USE.store(false, Ordering::Release);
    }
}

// SAFETY, for every call: these are safe from any thread while the surface
// exists, which is as long as `self`.
impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        Some(Api::Vulkan)
    }

    fn gpu(&self) -> String {
        let mut name = [0; 256];
        unsafe {
            ffi::android_vk_get_gpu_name(name.as_mut_ptr(), name.len() as c_int);
            CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned()
        }
    }

    fn place(&self, area: Rect) {
        unsafe { ffi::android_vk_update_rect(area.x, area.y, area.width, area.height) };
    }

    fn set_visible(&self, visible: bool) {
        unsafe { ffi::android_vk_set_hidden((!visible).into()) };
    }

    /// There is no pointer over it.
    fn set_cursor_visible(&self, _visible: bool) {}

    fn set_holes(&self, holes: &[Hole]) {
        let flat: Vec<[c_int; 4]> = holes.iter().map(|h| [h.area.x, h.area.y, h.area.width, h.area.height]).collect();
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
        let whole = (NOTE_SIZE.0 * NOTE_SIZE.1 * 4) as usize;
        match note.filter(|n| n.len() == whole) {
            Some(note) => unsafe {
                ffi::vk_hud_set_scale(scale);
                ffi::vk_hud_set_pixels(note.as_ptr(), NOTE_SIZE.0 as c_int, NOTE_SIZE.1 as c_int);
            },
            None => unsafe { ffi::vk_hud_clear() },
        }
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        match whole(marks) {
            Some((pixels, width, height)) => {
                unsafe { ffi::vk_aivision_set_pixels(pixels.as_ptr(), width, height) };
            }
            None => unsafe { ffi::vk_aivision_clear() },
        }
    }

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let stride = width as usize * 4;
        if width == 0 || height == 0 || rgba.len() < stride * height as usize {
            return false;
        }
        let (Ok(width), Ok(height), Ok(stride)) = (width.try_into(), height.try_into(), stride.try_into()) else { return false };
        unsafe { ffi::android_vk_try_submit(rgba.as_mut_ptr(), width, height, stride) != 0 }
    }
}
