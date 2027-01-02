//! A computer's camera, for reading QR codes.

use super::{Picture, qr::read_code};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

/// Built for this system.
pub const AVAILABLE: bool = cfg!(any(windows, target_os = "linux"));

/// Looks through the camera until it sees a code. Every picture goes to
/// `show`, which answers whether to go on; `None` if it did not.
pub fn scan(show: impl Fn(&Picture) -> bool) -> Result<Option<String>, String> {
    let mut found = None;
    watch(&mut |picture| {
        if !show(&picture) {
            return false;
        }
        found = read_code(&picture);
        found.is_none()
    })?;
    Ok(found)
}

#[cfg(target_os = "linux")]
use linux::watch;
#[cfg(windows)]
use windows::watch;

#[cfg(not(any(windows, target_os = "linux")))]
fn watch(_see: &mut dyn FnMut(Picture) -> bool) -> Result<(), String> {
    Err("The camera cannot be used on this system yet.".into())
}
