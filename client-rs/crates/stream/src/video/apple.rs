//! What the Metal renderer does alike on a Mac and on a phone.

use super::shared::whole_note;
use crate::ffi;

pub fn set_visible(visible: bool) {
    // SAFETY: safe from any thread while the view exists.
    unsafe { ffi::metal_video_set_hidden((!visible).into()) };
}

pub fn set_note(note: Option<&[u8]>, scale: f32) {
    // SAFETY, here and below: as above; the renderer copies the pixels.
    let Some((note, width, height)) = whole_note(note) else { return unsafe { ffi::metal_video_clear_hud_overlay() } };
    // Core Graphics wants the colours multiplied by the opacity.
    let through = |c: u8, a: u8| (u16::from(c) * u16::from(a) / 255) as u8;
    let note: Vec<u8> = note.as_chunks().0.iter().flat_map(|[r, g, b, a]| [through(*r, *a), through(*g, *a), through(*b, *a), *a]).collect();
    unsafe {
        ffi::metal_video_set_hud_overlay(note.as_ptr(), width, height, width * 4);
        ffi::metal_video_set_hud_scale(scale);
    }
}
