//! The camera through Video4Linux, with the C code of the Go client
//! (`v4l2camera_impl_linux.c`), which handles one at a time.

use std::{ffi::{CStr, c_char, c_int}, fs::File, io::ErrorKind, path::Path, sync::{Mutex, PoisonError}, time::{Duration, Instant}};

use slint::Rgb8Pixel;

use crate::platform::Picture;

/// Every camera has it, at a rate that makes for a live picture.
const WANTED: (c_int, c_int) = (640, 480);
/// Cameras need a moment to start.
const PATIENCE: Duration = Duration::from_secs(10);

unsafe extern "C" {
    fn v4l2_camera_open(wanted_width: c_int, wanted_height: c_int, width: *mut c_int, height: *mut c_int) -> c_int;
    fn v4l2_camera_read_frame(rgba: *mut u8, length: c_int) -> c_int;
    fn v4l2_camera_close();
}

/// The C code calls it by this name.
#[unsafe(no_mangle)]
extern "C" fn goV4L2CameraLog(text: *mut c_char, level: c_int) {
    // SAFETY: a string of the caller's, for the time of the call.
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    if level > 0 { tracing::warn!(target: "app", %text, "camera") } else { tracing::info!(target: "app", %text, "camera") }
}

/// Turned off when dropped.
struct Camera {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Camera {
    fn open() -> Option<Self> {
        let (mut width, mut height) = (0, 0);
        // SAFETY: the pointers live through the call.
        if unsafe { v4l2_camera_open(WANTED.0, WANTED.1, &mut width, &mut height) } == 0 {
            return None;
        }
        let mut camera = Self { width: 0, height: 0, rgba: Vec::new() };
        (camera.width, camera.height) = (width.try_into().ok()?, height.try_into().ok()?);
        camera.rgba = vec![0; camera.width as usize * camera.height as usize * 4];
        Some(camera)
    }

    /// `None` when it is not ready within half a second.
    fn picture(&mut self) -> Result<Option<Picture>, String> {
        // SAFETY: writes no more than the length given.
        match unsafe { v4l2_camera_read_frame(self.rgba.as_mut_ptr(), self.rgba.len() as c_int) } {
            0 => Err("The camera was disconnected.".into()),
            1 => {
                let mut picture = Picture::new(self.width, self.height);
                for (pixel, from) in picture.make_mut_slice().iter_mut().zip(self.rgba.chunks_exact(4)) {
                    *pixel = Rgb8Pixel::new(from[0], from[1], from[2]);
                }
                Ok(Some(picture))
            }
            _ => Ok(None),
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: opened, and only one is at a time.
        unsafe { v4l2_camera_close() };
    }
}

pub(super) fn watch(see: &mut dyn FnMut(Picture) -> bool) -> Result<(), String> {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut camera = Camera::open().ok_or_else(|| why_not(Path::new("/dev")))?;
    let mut last = Instant::now();
    loop {
        match camera.picture()? {
            Some(picture) => {
                if !see(picture) {
                    return Ok(());
                }
                last = Instant::now();
            }
            None if last.elapsed() > PATIENCE => return Err("The camera sends no picture.".into()),
            None => {}
        }
    }
}

/// What to tell the user when no camera could be opened.
fn why_not(devices: &Path) -> String {
    let mut tried = (0..16).map(|i| File::open(devices.join(format!("video{i}")))).filter(|f| !matches!(f, Err(e) if e.kind() == ErrorKind::NotFound)).peekable();
    if tried.peek().is_none() {
        "No camera was found on this computer.".into()
    } else if tried.all(|f| matches!(f, Err(e) if e.kind() == ErrorKind::PermissionDenied)) {
        "This user may not use the camera. Add the user to the group \"video\" and log in again.".into()
    } else {
        "The camera could not be used. Another app may be using it.".into()
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs, os::unix::fs::PermissionsExt};

    use super::*;

    #[test]
    fn the_user_is_told_what_is_wrong() {
        let devices = tempfile::tempdir().unwrap();
        assert!(why_not(devices.path()).starts_with("No camera"));
        let node = devices.path().join("video2");
        fs::write(&node, "").unwrap();
        assert!(why_not(devices.path()).contains("Another app"));
        fs::set_permissions(&node, fs::Permissions::from_mode(0)).unwrap();
        // Root may open everything.
        if File::open(&node).is_err() {
            assert!(why_not(devices.path()).contains("may not use"));
        }
    }

    #[test]
    #[ignore = "needs a camera that sees a code"]
    fn a_code_is_read_from_the_camera() {
        let (seen, start) = (Cell::new(0), Instant::now());
        let code = super::super::scan(|_| {
            seen.set(seen.get() + 1);
            start.elapsed() < Duration::from_secs(20)
        });
        println!("{} pictures, {code:?}", seen.get());
        assert!(code.unwrap().is_some_and(|c| c.starts_with("usbridge://connect")));
    }
}
