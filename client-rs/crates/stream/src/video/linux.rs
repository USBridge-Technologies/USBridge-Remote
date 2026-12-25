use std::{ffi::{CStr, c_int}, sync::{Mutex, PoisonError, atomic::{AtomicBool, Ordering}}};

use super::{Api, Hole, Input, NOTE_SIZE, Rect, Stats, VideoBackend, whole};
use crate::{Window, ffi};

/// The renderers keep their window in globals.
static IN_USE: AtomicBool = AtomicBool::new(false);
/// What they take, in rectangles.
const MOST_HOLES: usize = 1024;

/// Vulkan, or OpenGL where that does not work: in a child window on X11, in a
/// subsurface on Wayland.
///
/// A subsurface moves, hides and shows with the next picture of the window it
/// is on, so whoever does that has to have the window drawn again.
pub struct Overlay {
    api: Api,
    wayland: bool,
    /// Where it is, and the pixels per unit of the desktop there.
    placed: Mutex<(Rect, f32)>,
}

impl Overlay {
    /// Over `area` of `parent`, a window of this process.
    pub fn new(parent: Window, area: Rect, vsync: bool) -> Option<Self> {
        if IN_USE.swap(true, Ordering::AcqRel) {
            return None;
        }
        let Rect { x, y, width, height } = area;
        // SAFETY: a bad handle makes them fail; IN_USE keeps others out.
        let made = |api| unsafe {
            match (parent, api) {
                (Window::X11 { window, .. }, Api::Vulkan) => ffi::vk_video_create(window, x, y, width, height),
                (Window::X11 { window, .. }, _) => ffi::gl_video_create(window, x, y, width, height, vsync.into()),
                (Window::Wayland { display, surface }, Api::Vulkan) => ffi::vk_video_create_wayland(display, surface, x, y, width, height, 1.0),
                (Window::Wayland { display, surface }, _) => ffi::gl_video_create_wayland(display, surface, x, y, width, height, 1.0, vsync.into()),
            }
        } != 0;
        let Some(api) = [Api::Vulkan, Api::OpenGl].into_iter().find(|api| made(*api)) else {
            IN_USE.store(false, Ordering::Release);
            return None;
        };
        Some(Self { api, wayland: matches!(parent, Window::Wayland { .. }), placed: Mutex::new((area, 1.0)) })
    }

    fn vulkan(&self) -> bool {
        self.api == Api::Vulkan
    }
}

/// Whether the desktop shows HDR to Vulkan, and the GPU converts it.
pub fn hdr_supported() -> bool {
    // SAFETY: only asks the system.
    unsafe { ffi::vk_video_hdr_supported() != 0 }
}

/// Rounded corners as rows, each as wide as the shape is there; coarser ones
/// when that would be more than `most` rectangles.
fn rows(hole: &Hole, most: usize) -> Vec<[c_int; 4]> {
    let Rect { x, y, width, height } = hole.area;
    if width <= 0 || height <= 0 {
        return Vec::new();
    }
    let radius = hole.radius.clamp(0, width.min(height) / 2);
    let mut rows = vec![[x, y + radius, width, height - 2 * radius]];
    rows.retain(|row| row[3] > 0);
    let steps = radius.min((most.saturating_sub(1) / 2).try_into().unwrap_or(c_int::MAX));
    for step in 0..steps {
        let (from, to) = (radius * step / steps, radius * (step + 1) / steps);
        // From the middle of the row to the middle of the corner's circle.
        let up = f64::from(radius) - f64::from(from + to) / 2.0;
        let inset = (f64::from(radius) - (f64::from(radius).powi(2) - up * up).sqrt()).round() as c_int;
        let wide = width - 2 * inset;
        if wide > 0 {
            rows.push([x + inset, y + from, wide, to - from]);
            rows.push([x + inset, y + height - to, wide, to - from]);
        }
    }
    rows
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: created, and only once.
        unsafe { if self.vulkan() { ffi::vk_video_destroy() } else { ffi::gl_video_destroy() } };
        IN_USE.store(false, Ordering::Release);
    }
}

// SAFETY, for every call: these are safe from any thread while the window
// exists, which is as long as `self`.
impl VideoBackend for Overlay {
    fn api(&self) -> Option<Api> {
        Some(self.api)
    }

    fn gpu(&self) -> String {
        if !self.vulkan() {
            return String::new();
        }
        let mut name = [0; 256];
        unsafe {
            ffi::vk_video_get_gpu_name(name.as_mut_ptr(), name.len() as c_int);
            CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned()
        }
    }

    fn place(&self, area: Rect) {
        self.placed.lock().unwrap_or_else(PoisonError::into_inner).0 = area;
        unsafe { if self.vulkan() { ffi::vk_video_update_frame(area.x, area.y, area.width, area.height) } else { ffi::gl_video_update_frame(area.x, area.y, area.width, area.height) } };
    }

    fn set_scale(&self, scale: f32) {
        let area = {
            let mut placed = self.placed.lock().unwrap_or_else(PoisonError::into_inner);
            if !self.wayland || placed.1 == scale {
                return;
            }
            placed.1 = scale;
            placed.0
        };
        unsafe { if self.vulkan() { ffi::vk_video_set_wl_scale(scale) } else { ffi::gl_video_set_wl_scale(scale) } };
        self.place(area);
    }

    fn set_visible(&self, visible: bool) {
        let hidden = (!visible).into();
        unsafe { if self.vulkan() { ffi::vk_video_set_hidden(hidden) } else { ffi::gl_video_set_hidden(hidden) } };
    }

    /// Where the pointer is the app's, so is this.
    fn set_cursor_visible(&self, visible: bool) {
        if self.takes_pointer() {
            unsafe { ffi::vk_video_set_hide_cursor((!visible).into()) };
        }
    }

    fn set_holes(&self, holes: &[Hole]) {
        let most = MOST_HOLES / holes.len().max(1);
        let flat: Vec<[c_int; 4]> = holes.iter().flat_map(|hole| rows(hole, most)).collect();
        let (first, count) = (flat.as_ptr().cast(), flat.len() as c_int);
        unsafe { if self.vulkan() { ffi::vk_video_set_holes(first, count) } else { ffi::gl_video_set_holes(first, count) } };
    }

    /// It is above the app's window by itself.
    fn raise(&self) {}

    /// The renderers show each frame as it comes.
    fn set_smoothing(&self, _on: bool) {}

    fn stats(&self) -> Stats {
        let (mut rendered, mut submitted, mut fps, mut ready, mut first, mut width, mut height, mut gap) = (0, 0, 0.0, 0, 0, 0, 0, 0.0);
        // Its frame rate is up to seconds old, so callers count frames.
        unsafe {
            if self.vulkan() {
                ffi::vk_video_get_stats(&mut rendered, &mut submitted, &mut fps, &mut ready, &mut first, &mut width, &mut height, &mut gap);
                ffi::vk_video_clear_pending_stats();
            } else {
                ffi::gl_video_get_stats(&mut rendered, &mut submitted, &mut fps, &mut ready, &mut first, &mut width, &mut height);
            }
        }
        Stats {
            rendered: rendered.try_into().unwrap_or(0),
            submitted: submitted.try_into().unwrap_or(0),
            size: (width.try_into().unwrap_or(0), height.try_into().unwrap_or(0)),
            max_gap_ms: gap,
            decode_ms: None,
        }
    }

    /// Only a child window drawn with Vulkan does: the others let it through.
    fn takes_pointer(&self) -> bool {
        self.vulkan() && !self.wayland
    }

    fn next_input(&self) -> Option<Input> {
        let (mut kind, mut x, mut y, mut button) = (0, 0, 0, 0);
        if !self.takes_pointer() || unsafe { ffi::vk_video_next_event(&mut kind, &mut x, &mut y, &mut button) } == 0 {
            return None;
        }
        // X11 has the wheel's left before its right.
        let button = match button {
            6 => 7,
            7 => 6,
            other => other,
        };
        match kind {
            1 => Some(Input::Moved { x, y }),
            2 => Some(Input::Pressed { x, y, button }),
            3 => Some(Input::Released { x, y, button }),
            _ => None,
        }
    }

    fn set_note(&self, note: Option<&[u8]>, scale: f32) {
        let whole = (NOTE_SIZE.0 * NOTE_SIZE.1 * 4) as usize;
        let (width, height) = (NOTE_SIZE.0 as c_int, NOTE_SIZE.1 as c_int);
        unsafe {
            match (note.filter(|n| n.len() == whole), self.vulkan()) {
                (Some(note), true) => {
                    ffi::vk_hud_set_scale(scale);
                    ffi::vk_hud_set_pixels(note.as_ptr(), width, height);
                }
                (Some(note), false) => ffi::gl_video_hud_set_pixels(note.as_ptr(), width, height, scale),
                (None, true) => ffi::vk_hud_clear(),
                (None, false) => ffi::gl_video_hud_clear(),
            }
        }
    }

    fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        let (draw, clear): (unsafe extern "C" fn(_, _, _) -> _, unsafe extern "C" fn()) =
            if self.vulkan() { (ffi::vk_aivision_set_pixels, ffi::vk_aivision_clear) } else { (ffi::gl_video_marks_set_pixels, ffi::gl_video_marks_clear) };
        match whole(marks) {
            Some((pixels, width, height)) => {
                unsafe { draw(pixels.as_ptr(), width, height) };
            }
            None => unsafe { clear() },
        }
    }

    fn show(&self, rgba: &mut [u8], width: u32, height: u32) -> bool {
        let stride = width as usize * 4;
        if width == 0 || height == 0 || rgba.len() < stride * height as usize {
            return false;
        }
        let (Ok(width), Ok(height), Ok(stride)) = (width.try_into(), height.try_into(), stride.try_into()) else { return false };
        let submit = if self.vulkan() { ffi::vk_video_try_submit } else { ffi::gl_video_try_submit };
        unsafe { submit(rgba.as_mut_ptr(), width, height, stride) != 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(rows: &[[c_int; 4]], x: c_int, y: c_int) -> usize {
        rows.iter().filter(|[left, top, width, height]| (*left..left + width).contains(&x) && (*top..top + height).contains(&y)).count()
    }

    #[test]
    fn a_rounded_hole_is_whole_but_for_its_corners() {
        let hole = Hole { area: Rect { x: 10, y: 20, width: 60, height: 40 }, radius: 12 };
        let rows = rows(&hole, 200);
        assert_eq!(rows.len(), 25);
        for (x, y) in [(10, 20), (69, 20), (10, 59), (69, 59)] {
            assert_eq!(covers(&rows, x, y), 0, "the corner {x}, {y}");
        }
        for (x, y) in [(40, 20), (40, 59), (10, 40), (69, 40), (14, 24)] {
            assert_eq!(covers(&rows, x, y), 1, "{x}, {y}");
        }
        let area: c_int = rows.iter().map(|r| r[2] * r[3]).sum();
        let exact = 60.0 * 40.0 - (4.0 - std::f64::consts::PI) * 144.0;
        assert!((f64::from(area) - exact).abs() < 20.0, "{area} for {exact}");
    }

    #[test]
    fn holes_stay_within_what_the_renderer_takes() {
        let hole = |width, height, radius| Hole { area: Rect { x: 0, y: 0, width, height }, radius };
        assert_eq!(rows(&hole(50, 30, 0), 9), [[0, 0, 50, 30]]);
        assert!(rows(&hole(0, 30, 5), 9).is_empty());
        let circle = rows(&hole(400, 400, 1000), 41);
        assert!(circle.len() <= 41, "{}", circle.len());
        assert_eq!((covers(&circle, 200, 0), covers(&circle, 200, 399), covers(&circle, 0, 0)), (1, 1, 0));
        assert_eq!(rows(&hole(400, 400, 20), 1), [[0, 20, 400, 360]], "at least most of it");
    }
}
