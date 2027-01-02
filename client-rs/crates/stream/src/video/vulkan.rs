//! What the Vulkan renderers do alike on Windows, Linux and Android.

use super::shared::{whole, whole_note};
use crate::ffi;

pub fn set_note(note: Option<&[u8]>, scale: f32) {
    // SAFETY, here and below: safe from any thread while the window exists;
    // the renderer copies the pixels.
    match whole_note(note) {
        Some((note, width, height)) => unsafe {
            ffi::vk_hud_set_scale(scale);
            ffi::vk_hud_set_pixels(note.as_ptr(), width, height);
        },
        None => unsafe { ffi::vk_hud_clear() },
    }
}

pub fn set_marks(marks: Option<(&[u8], u32, u32)>) {
    match whole(marks) {
        Some((pixels, width, height)) => {
            unsafe { ffi::vk_aivision_set_pixels(pixels.as_ptr(), width, height) };
        }
        None => unsafe { ffi::vk_aivision_clear() },
    }
}
