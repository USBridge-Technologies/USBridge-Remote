//! What this computer has for the machine: its microphone, MIDI inputs and
//! cameras. A host with USBridge Streamer or a KVM makes USB devices of them.

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod camera;
#[cfg(windows)]
mod midi;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;
#[cfg(not(windows))]
mod elsewhere;
#[cfg(not(windows))]
use elsewhere as system;

#[cfg(any(windows, target_os = "macos"))]
use std::ffi::c_void;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use std::{ffi::{CStr, c_char, c_int}, ptr::NonNull, time::Duration};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread::JoinHandle};

bitflags::bitflags! {
    /// Limelight.h: LI_FF_USBRIDGE_*. What a host has a device for.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Takes: u32 {
        const MIDI = 0x20000;
        const MICROPHONE = 0x40000;
        const CAMERA = 0x80000;
    }
}

/// Which of this system's devices can be captured yet.
pub const SUPPORTED: Takes = if cfg!(windows) {
    Takes::all()
} else if cfg!(any(target_os = "macos", target_os = "linux")) {
    Takes::CAMERA
} else {
    Takes::empty()
};

/// A device to capture. The id stays the same while it is connected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inputs {
    pub microphones: Vec<Input>,
    pub midi: Vec<Input>,
    pub cameras: Vec<Input>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// The one with this id while it is there, and the system's own otherwise.
    Microphone(String),
    Midi(String),
    Camera(String),
}

impl Source {
    pub fn needs(&self) -> Takes {
        match self {
            Self::Microphone(_) => Takes::MICROPHONE,
            Self::Midi(_) => Takes::MIDI,
            Self::Camera(_) => Takes::CAMERA,
        }
    }
}

/// One message of the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    /// 20 ms in Opus; the number tells the host what was lost.
    Voice { number: u16, opus: &'a [u8] },
    Midi(&'a [u8]),
    /// H.264 with start codes.
    Picture { number: u16, key: bool, data: &'a [u8] },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CaptureError {
    #[error("Windows does not let desktop apps use the microphone. Allow it in Settings → Privacy & security → Microphone.")]
    MicrophoneDenied,
    #[cfg_attr(windows, error("Windows does not let desktop apps use the camera. Allow it in Settings → Privacy & security → Camera."))]
    #[cfg_attr(target_os = "macos", error("macOS does not let USBridge use the camera. Allow it in System Settings → Privacy & Security → Camera, then switch it on again."))]
    #[cfg_attr(not(any(windows, target_os = "macos")), error("This user may not use the camera. Add the user to the group \"video\" and log in again."))]
    CameraDenied,
    #[error("The device is not connected any more.")]
    Gone,
    #[error("The device could not be opened: {0}")]
    Failed(String),
}

/// The devices there are now. Asks the system, which may take a while; it does
/// not turn any of them on.
pub fn inputs() -> Inputs {
    system::inputs()
}

/// A device in use. Dropping it waits until it is let go of, for up to a few
/// frames: not for the UI thread.
#[derive(Debug)]
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Opens the device, which may take seconds. `send` says whether the piece
    /// went out; it is called from a thread of the capture.
    pub fn start(source: &Source, send: impl FnMut(Piece) -> bool + Send + 'static) -> Result<Self, CaptureError> {
        system::start(source, Box::new(send))
    }

    /// No longer once the device has gone.
    pub fn runs(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// The system's devices belong to the thread that opens them, so `open` and
    /// `run` share one.
    #[cfg_attr(not(any(windows, target_os = "macos", target_os = "linux", test)), expect(dead_code, reason = "nothing to capture with yet"))]
    fn spawn<D>(
        name: &str,
        open: impl FnOnce() -> Result<D, CaptureError> + Send + 'static,
        run: impl FnOnce(D, &AtomicBool) + Send + 'static,
    ) -> Result<Self, CaptureError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (opened, wait) = mpsc::channel();
        let thread = std::thread::Builder::new().name(name.into()).spawn({
            let stop = stop.clone();
            move || match open() {
                Ok(device) => {
                    let _ = opened.send(Ok(()));
                    run(device, &stop);
                }
                Err(error) => {
                    let _ = opened.send(Err(error));
                }
            }
        });
        let thread = thread.map_err(|e| CaptureError::Failed(e.to_string()))?;
        wait.recv().unwrap_or_else(|_| Err(CaptureError::Failed("the capture stopped".into())))?;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Its own thread may be the last to hold the owner.
        if let Some(thread) = self.thread.take().filter(|t| t.thread().id() != std::thread::current().id()) {
            let _ = thread.join();
        }
    }
}

type Sink = Box<dyn FnMut(Piece) -> bool + Send>;

/// Lines of an id and a name, from a list of the C code.
#[cfg(any(windows, target_os = "macos"))]
fn parse(text: &str, line: char, column: char) -> Vec<Input> {
    text.split(line)
        .filter_map(|line| line.split_once(column))
        .filter(|(id, _)| !id.is_empty())
        .map(|(id, name)| Input { id: id.into(), name: if name.is_empty() { id } else { name }.into() })
        .collect()
}

/// The text of a list the C code makes, which `free` takes back.
#[cfg(any(windows, target_os = "macos"))]
fn listed(list: unsafe extern "C" fn() -> *mut c_char, free: unsafe extern "C" fn(*mut c_void)) -> String {
    // SAFETY: the lists give a string of their own, or nothing.
    unsafe {
        let text = list();
        if text.is_null() {
            return String::new();
        }
        let copy = CStr::from_ptr(text).to_string_lossy().into_owned();
        free(text.cast());
        copy
    }
}

/// Runs an `open` of the C code, which says what went wrong in a buffer.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn opened<T>(open: impl FnOnce(*mut c_char, c_int) -> *mut T, refused: impl FnOnce() -> Option<CaptureError>) -> Result<NonNull<T>, CaptureError> {
    let mut error = [0 as c_char; 256];
    let device = open(error.as_mut_ptr(), error.len() as c_int);
    NonNull::new(device).ok_or_else(|| {
        // SAFETY: the buffer was zeroed, and the C code ends its text.
        let text = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned();
        refused().unwrap_or(CaptureError::Failed(text))
    })
}

/// Sleeps, but not past the end of the capture.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
fn pause(time: Duration, stop: &AtomicBool) {
    const STEP: Duration = Duration::from_millis(50);
    for _ in 0..time.div_duration_f32(STEP) as u32 {
        if stop.load(Ordering::Acquire) {
            return;
        }
        std::thread::sleep(STEP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    use std::time::Duration;

    #[test]
    fn a_capture_ends_with_its_owner_or_its_device() {
        let (sent, seen) = mpsc::channel();
        let run = move |_: u8, stop: &AtomicBool| {
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(1));
            }
            sent.send(()).unwrap();
        };
        let capture = Capture::spawn("test", || Ok(1), run).unwrap();
        assert!(capture.runs());
        drop(capture);
        assert_eq!(seen.try_recv(), Ok(()), "the device is let go of before the owner goes on");

        let gone = Capture::spawn("test", || Ok(1), |_, _| {}).unwrap();
        while gone.runs() {
            std::thread::yield_now();
        }
        assert_eq!(Capture::spawn("test", || Err::<u8, _>(CaptureError::Gone), |_, _| {}).unwrap_err(), CaptureError::Gone);
    }
}
