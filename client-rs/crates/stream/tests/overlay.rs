#![cfg(windows)]
//! Draws in a real window for a moment. Run with `--ignored`.

use std::{ptr::null, thread::sleep, time::Duration};

use usbridge_stream::video::{Overlay, Rect, VideoBackend};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};

#[test]
#[ignore = "opens a window"]
fn pictures_reach_the_screen() {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let area = Rect { x: 40, y: 40, width: 320, height: 180 };
    let window = unsafe {
        let style = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_POPUP | WS_VISIBLE);
        CreateWindowExW(style.0, class.as_ptr(), null(), style.1, area.x, area.y, area.width, area.height, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), null())
    };
    assert!(!window.is_null());

    let overlay = Overlay::new(window as usize, area, false).expect("some renderer works");
    assert!(Overlay::new(window as usize, area, false).is_none(), "one at a time");
    println!("{:?} on {}", overlay.api(), overlay.gpu());
    let mut picture = [30, 160, 110, 255].repeat(640 * 360);
    for _ in 0..60 {
        overlay.show(&mut picture, 640, 360);
        sleep(Duration::from_millis(16));
    }
    let stats = overlay.stats();
    println!("{stats:?}");
    drop(overlay);
    unsafe { DestroyWindow(window) };
    assert!(stats.rendered >= 20, "{stats:?}");
    assert_eq!(stats.size, (640, 360));
}
