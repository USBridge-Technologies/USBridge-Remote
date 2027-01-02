//! Asks UIKit, through `native/ios.m`.

use std::{
    ffi::{CStr, CString, c_char, c_int, c_long},
    io,
    path::PathBuf,
};

pub use super::{game_layer::*, keys::{on_window_event, window_handle}};

unsafe extern "C" {
    fn us_ios_free(text: *mut c_char);
    fn us_ios_copy_text(text: *const c_char);
    fn us_ios_read_text() -> *mut c_char;
    fn us_ios_pasteboard_stamp() -> c_long;
    fn us_ios_open_url(url: *const c_char) -> c_int;
    fn us_ios_folder(documents: c_int) -> *mut c_char;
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

/// Not yet: the camera of iPhones needs AVFoundation of its own.
pub const SCANS_QR: bool = false;

pub fn scan_qr(_show: impl Fn(&super::Picture) -> bool) -> Result<Option<String>, String> {
    Err("Scanning is not available on iPhone yet.".into())
}

/// The window is the whole screen already.
pub fn fullscreen_changed(_on: bool) {}
