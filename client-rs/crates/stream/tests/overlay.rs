#![cfg(any(windows, target_os = "linux"))]
//! Draws in a real window for a moment. Run with `--ignored`.

use std::{thread::sleep, time::Duration};

use usbridge_stream::{Window, video::{Overlay, Rect, VideoBackend}};

const AREA: Rect = Rect { x: 40, y: 40, width: 320, height: 180 };

#[cfg(windows)]
#[test]
#[ignore = "opens a window"]
fn pictures_reach_the_screen() {
    use std::ptr::null;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};

    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let window = unsafe {
        let style = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_POPUP | WS_VISIBLE);
        CreateWindowExW(style.0, class.as_ptr(), null(), style.1, AREA.x, AREA.y, AREA.width, AREA.height, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), null())
    };
    assert!(!window.is_null());

    draw_on(window as usize);
    unsafe { DestroyWindow(window) };
}

/// The X server may be Xwayland. `USBRIDGE_VK_DISABLE=1` is for OpenGL.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "opens a window"]
fn pictures_reach_the_screen() {
    use std::{ffi::{c_char, c_int, c_ulong}, ptr::null};
    unsafe extern "C" {
        fn XInitThreads() -> c_int;
        fn XOpenDisplay(name: *const c_char) -> usize;
        fn XDefaultRootWindow(display: usize) -> c_ulong;
        fn XCreateSimpleWindow(display: usize, parent: c_ulong, x: c_int, y: c_int, w: u32, h: u32, border: u32, border_color: c_ulong, color: c_ulong) -> c_ulong;
        fn XMapWindow(display: usize, window: c_ulong) -> c_int;
        fn XSync(display: usize, discard: c_int) -> c_int;
        fn XCloseDisplay(display: usize) -> c_int;
    }
    let (display, window) = unsafe {
        XInitThreads();
        let display = XOpenDisplay(null());
        assert_ne!(display, 0, "no X server");
        let window = XCreateSimpleWindow(display, XDefaultRootWindow(display), 0, 0, 400, 260, 0, 0, 0);
        XMapWindow(display, window);
        XSync(display, 0);
        (display, window)
    };
    draw_on(Window::X11 { display, window: window as usize });
    unsafe { XCloseDisplay(display) };
}

fn draw_on(window: Window) {
    let overlay = Overlay::new(window, AREA, false).expect("some renderer works");
    assert!(Overlay::new(window, AREA, false).is_none(), "one at a time");
    println!("{:?} on {}", overlay.api(), overlay.gpu());
    let mut picture = [30, 160, 110, 255].repeat(640 * 360);
    for _ in 0..60 {
        overlay.show(&mut picture, 640, 360);
        sleep(Duration::from_millis(16));
    }
    let stats = overlay.stats();
    println!("{stats:?}");
    drop(overlay);
    assert!(stats.rendered >= 20, "{stats:?}");
    assert_eq!(stats.size, (640, 360));
}
