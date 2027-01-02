//! What the renderers have in common: each keeps its window in globals, and
//! takes pictures, holes and events in the same form.

use std::{ffi::{CStr, c_char, c_int}, sync::atomic::{AtomicBool, Ordering}};

#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
use super::Hole;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use super::Input;
use super::NOTE_SIZE;

static IN_USE: AtomicBool = AtomicBool::new(false);

/// The renderer, for one window at a time. Free again once this is dropped, so
/// it is the last field of an overlay.
pub struct Claim(());

impl Claim {
    pub fn new() -> Option<Self> {
        (!IN_USE.swap(true, Ordering::AcqRel)).then_some(Self(()))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        IN_USE.store(false, Ordering::Release);
    }
}

/// # Safety
/// `ask` writes a C string no longer than it is told.
pub unsafe fn gpu_name(ask: unsafe extern "C" fn(*mut c_char, c_int)) -> String {
    let mut name = [0; 256];
    // SAFETY: as promised by the caller.
    unsafe {
        ask(name.as_mut_ptr(), name.len() as c_int);
        CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned()
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "ios"))]
pub fn flat(holes: &[Hole]) -> Vec<[c_int; 5]> {
    holes.iter().map(|h| [h.area.x, h.area.y, h.area.width, h.area.height, h.radius]).collect()
}

/// An event of the mouse, by the numbers of the C code.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn pointer(kind: c_int, x: c_int, y: c_int, button: c_int) -> Option<Input> {
    match kind {
        1 => Some(Input::Moved { x, y }),
        2 => Some(Input::Pressed { x, y, button }),
        3 => Some(Input::Released { x, y, button }),
        _ => None,
    }
}

/// A note whose pixels are all there, with its size.
pub fn whole_note(note: Option<&[u8]>) -> Option<(&[u8], c_int, c_int)> {
    whole(note.map(|pixels| (pixels, NOTE_SIZE.0, NOTE_SIZE.1)))
}

/// Pixels that are all there, as the renderers take them.
pub fn whole(pixels: Option<(&[u8], u32, u32)>) -> Option<(&[u8], c_int, c_int)> {
    let (pixels, width, height) = pixels?;
    let size = width as usize * height as usize * 4;
    (size > 0 && pixels.len() == size).then_some((pixels, width.try_into().ok()?, height.try_into().ok()?))
}

/// Width, height and bytes in a row of a picture that has at least so many pixels.
pub fn picture(rgba: &[u8], width: u32, height: u32) -> Option<(c_int, c_int, c_int)> {
    let stride = width as usize * 4;
    if width == 0 || height == 0 || rgba.len() < stride * height as usize {
        return None;
    }
    Some((width.try_into().ok()?, height.try_into().ok()?, stride.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_pictures_are_drawn() {
        let pixels = [0; 2 * 3 * 4];
        assert_eq!(picture(&pixels, 2, 3), Some((2, 3, 8)));
        assert_eq!(picture(&pixels, 2, 2), Some((2, 2, 8)), "more than enough will do");
        assert_eq!((picture(&pixels, 3, 3), picture(&pixels, 0, 3)), (None, None));
        assert!(whole(Some((&pixels, 2, 3))).is_some());
        assert!(whole(Some((&pixels, 2, 2))).is_none() && whole(Some((&[], 0, 0))).is_none() && whole_note(Some(&pixels)).is_none());
    }

    #[test]
    fn the_renderer_is_claimed_once() {
        let claim = Claim::new().unwrap();
        assert!(Claim::new().is_none());
        drop(claim);
        assert!(Claim::new().is_some());
    }
}
