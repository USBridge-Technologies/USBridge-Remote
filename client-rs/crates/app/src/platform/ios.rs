//! Asks UIKit, through `native/ios.m` and `native/ios_controls.m`, and the
//! QR scanner of the Go client.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_long},
    io,
    path::PathBuf,
    time::Duration,
};

use slint::{ComponentHandle, winit_030::{WinitWindowAccessor, winit::platform::ios::WindowExtIOS}};

pub use super::keys::{on_window_event, window_handle};
use crate::ui::AppWindow;

unsafe extern "C" {
    fn us_ios_free(text: *mut c_char);
    fn us_ios_copy_text(text: *const c_char);
    fn us_ios_read_text() -> *mut c_char;
    fn us_ios_pasteboard_stamp() -> c_long;
    fn us_ios_open_url(url: *const c_char) -> c_int;
    fn us_ios_folder(documents: c_int) -> *mut c_char;
    fn us_ios_open_sign_in(url: *const c_char) -> c_int;
    fn us_ios_close_sign_in();
    fn us_ios_buzz();
    fn us_ios_set_landscape(on: c_int);
    fn us_ios_camera_denied() -> c_int;
    fn us_ios_lay_controls(layout: *const c_char, x: c_int, y: c_int, width: c_int, height: c_int);
    fn ios_launch_qr_scanner();
    fn ios_qr_get_status(status: *mut c_int, text: *mut c_char, room: c_int);
    fn ios_qr_clear();
}

/// Takes over a string of `native/ios.m`.
fn taken(text: *mut c_char) -> Option<String> {
    if text.is_null() {
        return None;
    }
    // SAFETY: a string it made with malloc, freed once here.
    let owned = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
    unsafe { us_ios_free(text) };
    Some(owned)
}

fn folder(documents: bool) -> Option<PathBuf> {
    // SAFETY: returns a string or null.
    taken(unsafe { us_ios_folder(documents.into()) }).map(PathBuf::from)
}

/// Where the app keeps what it knows: backed up, out of the user's sight.
pub fn data_folder() -> PathBuf {
    folder(false).unwrap_or_else(std::env::temp_dir).join("v4")
}

pub fn copy_text(text: String) -> Result<(), String> {
    let text = CString::new(text).map_err(|e| e.to_string())?;
    // SAFETY: a string that lives through the call.
    unsafe { us_ios_copy_text(text.as_ptr()) };
    Ok(())
}

pub fn read_text() -> Option<String> {
    // SAFETY: returns a string or null.
    taken(unsafe { us_ios_read_text() })
}

pub(super) fn clipboard_stamp() -> io::Result<u64> {
    // SAFETY: reads a number.
    Ok(unsafe { us_ios_pasteboard_stamp() }.cast_unsigned() as u64)
}

pub fn open_url(url: &str) -> Result<(), String> {
    let url = CString::new(url).map_err(|e| e.to_string())?;
    // SAFETY: a string that lives through the call.
    (unsafe { us_ios_open_url(url.as_ptr()) } != 0).then_some(()).ok_or_else(|| "This is not a link.".into())
}

/// To the app's documents, which the Files app shows under "On My iPhone".
pub fn save_download(name: &str, content: &[u8]) -> Result<String, String> {
    let path = folder(true).ok_or("The app has no documents folder.")?.join(name);
    std::fs::write(&path, content).map(|()| path.display().to_string()).map_err(|e| e.to_string())
}

/// Opens it over the app, which `come_back` shows again.
pub fn open_sign_in(url: &str) -> Result<(), String> {
    let page = CString::new(url).map_err(|e| e.to_string())?;
    // SAFETY: a string that lives through the call.
    if unsafe { us_ios_open_sign_in(page.as_ptr()) } != 0 { Ok(()) } else { open_url(url) }
}

pub fn come_back() {
    // SAFETY: goes to the main thread itself.
    unsafe { us_ios_close_sign_in() };
}

/// Can read QR codes with a camera.
pub const SCANS_QR: bool = true;

/// Waits until a code is scanned; `None` if the user changed their mind.
pub fn scan_qr(_show: impl Fn(&super::Picture) -> bool) -> Result<Option<String>, String> {
    let denied = || unsafe { us_ios_camera_denied() } != 0;
    let refused = || Err("Allow the camera for USBridge in the settings.".into());
    if denied() {
        return refused();
    }
    let mut text = [0; 4096];
    // SAFETY: it writes a C string no longer than it is told.
    unsafe { ios_launch_qr_scanner() };
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let mut status = 0;
        unsafe { ios_qr_get_status(&mut status, text.as_mut_ptr(), text.len() as c_int) };
        if status == 0 {
            continue;
        }
        unsafe { ios_qr_clear() };
        return match status {
            1 => Ok(Some(unsafe { CStr::from_ptr(text.as_ptr()) }.to_string_lossy().into_owned())),
            _ if denied() => refused(),
            _ => Ok(None),
        };
    }
}

/// Turns the phone with the picture, and puts away what the system shows over it.
pub fn fullscreen_changed(window: &AppWindow, on: bool) {
    window.window().with_winit_window(|w| {
        w.set_prefers_status_bar_hidden(on);
        w.set_prefers_home_indicator_hidden(on);
    });
    // SAFETY, here and below: goes to the main thread itself.
    unsafe { us_ios_set_landscape(on.into()) };
}

/// A finger feels it.
pub fn buzz() {
    unsafe { us_ios_buzz() };
}

/// # Safety
/// `marks` has room for `count` numbers.
#[unsafe(no_mangle)]
unsafe extern "C" fn us_ios_touched(finger: c_int, phase: c_int, x: f32, y: f32, marks: *mut f32, count: c_int) {
    let numbers = super::touch_layer::touched(finger, phase, (x, y));
    // The layout may just have changed.
    let count = numbers.len().min(count.try_into().unwrap_or(0));
    if count > 0 {
        // SAFETY: as promised by the caller.
        unsafe { marks.copy_from_nonoverlapping(numbers.as_ptr(), count) };
    }
}

/// `area` is in pixels of the window.
pub fn show_controls([x, y, width, height]: [i32; 4], layout: &str) {
    let Ok(layout) = CString::new(layout) else { return };
    // SAFETY: a string that lives through the call.
    unsafe { us_ios_lay_controls(layout.as_ptr(), x, y, width, height) };
}

pub fn hide_controls() {
    unsafe { us_ios_lay_controls(std::ptr::null(), 0, 0, 0, 0) };
}
