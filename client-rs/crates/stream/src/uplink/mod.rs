//! What this computer has for the machine: its microphone, MIDI inputs and
//! cameras. A host with USBridge Streamer or a KVM makes USB devices of them.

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

use std::{sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc}, thread::JoinHandle};

/// Whether this system's devices can be captured yet.
pub const SUPPORTED: bool = cfg!(windows);

bitflags::bitflags! {
    /// Limelight.h: LI_FF_USBRIDGE_*. What a host has a device for.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Takes: u32 {
        const MIDI = 0x20000;
        const MICROPHONE = 0x40000;
        const CAMERA = 0x80000;
    }
}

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
    #[error("Windows does not let desktop apps use the camera. Allow it in Settings → Privacy & security → Camera.")]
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
    #[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "nothing to capture with yet"))]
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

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
