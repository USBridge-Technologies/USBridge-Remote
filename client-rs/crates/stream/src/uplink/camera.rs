//! Cameras, with the C code of the Go client: Media Foundation on Windows,
//! AVFoundation on macOS, Video4Linux on Linux. All of it gives H.264.

use std::{ffi::{CString, c_char, c_int, c_void}, ptr::{self, NonNull}, sync::atomic::{AtomicBool, Ordering}, time::Duration};

use super::{Capture, CaptureError, Input, Piece, Sink, opened, pause};

const CAMERA_BITRATE: c_int = 6_000_000;
/// Until the network has caught up with a camera.
const CATCH_UP: Duration = Duration::from_millis(100);
/// The camera the USBridge agent makes on a computer.
const OWN_CAMERA: &str = "USBridge Camera";

/// `struct wincam`, `struct avcam` or `struct cam`.
#[repr(C)]
struct CCamera(c_void);

#[cfg(windows)]
mod system {
    use super::{super::{listed, parse, windows}, *};

    unsafe extern "C" {
        fn wincam_list() -> *mut c_char;
        fn us_free(text: *mut c_void);
        #[link_name = "wincam_open"]
        pub fn open(id: *const c_char, bitrate: c_int, error: *mut c_char, length: c_int) -> *mut CCamera;
        #[link_name = "wincam_read_encode"]
        pub fn read_encode(camera: *mut CCamera, force_key: c_int, out: *mut *mut u8, key: *mut c_int) -> c_int;
        #[link_name = "wincam_close"]
        pub fn close(camera: *mut CCamera);
    }

    pub fn cameras() -> Vec<Input> {
        parse(&listed(wincam_list, us_free), '\n', '\t')
    }

    /// Windows does not ask.
    pub fn allowed() -> Result<(), CaptureError> {
        Ok(())
    }

    pub fn denied() -> bool {
        windows::denied("webcam")
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::time::Instant;

    use super::{super::{listed, parse}, *};

    /// For the user to answer macOS. After that the camera can be switched on
    /// again.
    const ANSWER: Duration = Duration::from_secs(60);
    const LOOK_AGAIN: Duration = Duration::from_millis(100);

    unsafe extern "C" {
        fn avcam_list() -> *mut c_char;
        /// 0 while the user has not been asked, 1 for yes, 2 for no.
        fn avcam_permission_status() -> c_int;
        fn avcam_request_permission();
        fn free(text: *mut c_void);
        #[link_name = "avcam_open"]
        pub fn open(id: *const c_char, bitrate: c_int, error: *mut c_char, length: c_int) -> *mut CCamera;
        #[link_name = "avcam_read_encode"]
        pub fn read_encode(camera: *mut CCamera, force_key: c_int, out: *mut *mut u8, key: *mut c_int) -> c_int;
        #[link_name = "avcam_close"]
        pub fn close(camera: *mut CCamera);
    }

    /// The C code tells the answer; `allowed` asks for it instead.
    #[unsafe(no_mangle)]
    extern "C" fn usbridgeCamPermissionResult(_granted: c_int) {}

    pub fn cameras() -> Vec<Input> {
        parse(&listed(avcam_list, free), '\n', '\t')
    }

    /// Without a yes the camera opens all the same and gives black pictures.
    pub fn allowed() -> Result<(), CaptureError> {
        // SAFETY: neither takes anything.
        let status = || unsafe { avcam_permission_status() };
        if status() == 0 {
            unsafe { avcam_request_permission() };
            let asked = Instant::now();
            while status() == 0 && asked.elapsed() < ANSWER {
                std::thread::sleep(LOOK_AGAIN);
            }
        }
        if status() == 1 { Ok(()) } else { Err(CaptureError::CameraDenied) }
    }

    pub fn denied() -> bool {
        // SAFETY: as above.
        unsafe { avcam_permission_status() == 2 }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::{fs, path::Path};

    use super::*;

    unsafe extern "C" {
        fn cam_is_capture_device(path: *const c_char) -> c_int;
        #[link_name = "cam_open"]
        pub fn open(id: *const c_char, bitrate: c_int, error: *mut c_char, length: c_int) -> *mut CCamera;
        #[link_name = "cam_read_encode"]
        pub fn read_encode(camera: *mut CCamera, force_key: c_int, out: *mut *mut u8, key: *mut c_int) -> c_int;
        #[link_name = "cam_close"]
        pub fn close(camera: *mut CCamera);
    }

    /// The numbers of the nodes in `/dev`, in order.
    fn nodes(folder: &Path) -> Vec<u32> {
        let names = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
        let mut numbers: Vec<u32> = names.filter_map(|n| n.strip_prefix("video")?.parse().ok()).collect();
        numbers.sort_unstable();
        numbers
    }

    pub fn cameras() -> Vec<Input> {
        let folder = Path::new("/sys/class/video4linux");
        let camera = |number| {
            let id = format!("/dev/video{number}");
            let path = CString::new(id.as_str()).ok()?;
            // A camera has other nodes as well. SAFETY: the path lives until it returns.
            if unsafe { cam_is_capture_device(path.as_ptr()) } == 0 {
                return None;
            }
            let name = fs::read_to_string(folder.join(format!("video{number}/name"))).unwrap_or_default();
            let name = if name.trim().is_empty() { id.clone() } else { name.trim().into() };
            Some(Input { id, name })
        };
        nodes(folder).into_iter().filter_map(camera).collect()
    }

    /// Linux does not ask.
    pub fn allowed() -> Result<(), CaptureError> {
        Ok(())
    }

    /// What went wrong is in the text of the C code.
    pub fn denied() -> bool {
        false
    }
}

pub fn inputs() -> Vec<Input> {
    let mut cameras = system::cameras();
    // It would show the machine its own picture.
    cameras.retain(|c| !c.name.starts_with(OWN_CAMERA));
    cameras
}

pub fn start(id: String, send: Sink) -> Result<Capture, CaptureError> {
    Capture::spawn("camera", move || Camera::open(&id), move |camera, stop| film(camera, send, stop))
}

struct Camera(NonNull<CCamera>);

impl Camera {
    fn open(id: &str) -> Result<Self, CaptureError> {
        system::allowed()?;
        let id = CString::new(id).map_err(|_| CaptureError::Gone)?;
        // SAFETY: the id lives until it returns.
        opened(|error, length| unsafe { system::open(id.as_ptr(), CAMERA_BITRATE, error, length) }, || system::denied().then_some(CaptureError::CameraDenied)).map(Self)
    }

    /// The next picture and whether it stands alone. Empty while there is none
    /// yet, `None` once the camera is gone.
    fn read(&mut self, force_key: bool) -> Option<(&[u8], bool)> {
        let (mut out, mut key) = (ptr::null_mut(), 0);
        // SAFETY: what it points at stays until the next call, which needs
        // `self` again.
        unsafe {
            let length = system::read_encode(self.0.as_ptr(), force_key.into(), &mut out, &mut key);
            let length = usize::try_from(length).ok()?;
            Some((if length == 0 { &[] } else { std::slice::from_raw_parts(out, length) }, key != 0))
        }
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: opened, and closed only here.
        unsafe { system::close(self.0.as_ptr()) };
    }
}

fn film(mut camera: Camera, mut send: Sink, stop: &AtomicBool) {
    let (mut number, mut broken) = (0u16, true);
    while !stop.load(Ordering::Acquire) {
        let Some((data, key)) = camera.read(broken) else {
            tracing::warn!(target: "uplink", "the camera stopped");
            return;
        };
        if data.is_empty() {
            continue;
        }
        number = number.wrapping_add(1);
        // After a gap only a picture that stands alone can be shown.
        broken = !send(Piece::Picture { number, key, data });
        if broken {
            pause(CATCH_UP, stop);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// Turns the first camera on for a moment.
    #[test]
    #[ignore = "needs a camera and the permission to use it"]
    fn a_camera_gives_h264() {
        let camera = inputs().into_iter().next().expect("a camera");
        let (sent, seen) = mpsc::channel();
        let send = move |piece: Piece| {
            let Piece::Picture { number, key, data } = piece else { panic!("{piece:?}") };
            sent.send((number, key, data[..5].to_vec(), data.len())).is_ok()
        };
        let capture = start(camera.id, Box::new(send)).unwrap();
        let pictures: Vec<_> = (0..30).map(|_| seen.recv_timeout(Duration::from_secs(10)).expect("a picture")).collect();
        drop(capture);
        println!("{}: {:?}", camera.name, pictures.iter().map(|p| p.3).collect::<Vec<_>>());
        let (number, key, start, _) = &pictures[0];
        assert!(*number == 1 && *key && start.starts_with(&[0, 0, 0, 1]), "it begins with a picture that stands alone");
    }
}
