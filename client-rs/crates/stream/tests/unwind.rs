#![cfg(all(windows, target_pointer_width = "64"))]
//! The table Windows walks the stack with has to be sorted. A native library
//! with a broken one makes panics anywhere in the program crash at random.

use usbridge_stream::video::{Overlay, Rect};

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn the_unwind_table_is_sorted() {
    // Links the renderers in. There is no window to draw over.
    assert!(Overlay::new(0, Rect::default(), false).is_none());

    let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let header = u32_at(&exe, 0x3c);
    let section_count = u16::from_le_bytes([exe[header + 6], exe[header + 7]]);
    let optional = header + 24;
    let sections = optional + usize::from(u16::from_le_bytes([exe[header + 20], exe[header + 21]]));
    // The exception directory: the fourth, after 112 bytes of fields.
    let (address, size) = (u32_at(&exe, optional + 136), u32_at(&exe, optional + 140));
    let section = (0..section_count.into()).map(|i| sections + i * 40).find(|s| u32_at(&exe, s + 12) == address).unwrap();
    let start = u32_at(&exe, section + 20);

    let entries: Vec<_> = (start..start + size).step_by(12).map(|at| (u32_at(&exe, at), u32_at(&exe, at + 4))).collect();
    assert!(entries.len() > 3000, "the libraries are part of this test: {}", entries.len());
    let bad = entries.windows(2).filter(|pair| pair[0].1 > pair[1].0).count();
    assert_eq!(bad, 0, "functions out of order");
}
