//! The gamepads of this computer: which there are, what is done with them,
//! and their motors.

use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::JoinHandle, time::{Duration, Instant}};

#[cfg(windows)]
mod sdl;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as system;
#[cfg(not(windows))]
mod elsewhere;
#[cfg(not(windows))]
use elsewhere as system;

pub const SUPPORTED: bool = cfg!(windows);

/// What did not change is still said this often: the host may have made its
/// gamepad anew.
const REPEAT: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pad {
    pub id: String,
    pub name: String,
    /// "0x045e", or empty when the system does not say.
    pub vendor: String,
    pub product: String,
}

/// What the host makes of a gamepad for its games.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Xbox,
    DualShock4,
    DualSense,
}

/// The whole state of one, as Limelight.h has it. Right and up are positive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub buttons: u32,
    pub triggers: [u8; 2],
    pub left: [i16; 2],
    pub right: [i16; 2],
}

/// Those connected now. Takes a moment: not for the UI thread.
pub fn list() -> Vec<Pad> {
    system::list()
}

/// Sets the slow and the fast motor. Nothing happens on one without them.
pub fn rumble(id: &str, low: u16, high: u16) {
    system::rumble(id, low, high);
}

/// Reads a gamepad until it is dropped.
pub struct Capture {
    ends: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// `sink` gets `None` last, when the gamepad is gone.
    pub fn start(id: &str, mut sink: impl FnMut(Option<State>) + Send + 'static) -> Option<Self> {
        let mut read = system::open(id)?;
        let ends = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new().name("gamepad".into()).spawn({
            let ends = ends.clone();
            move || {
                let mut last: Option<(State, Instant)> = None;
                while !ends.load(Ordering::Acquire) {
                    let Some(state) = read() else { return sink(None) };
                    if last.is_none_or(|(before, at)| before != state || at.elapsed() >= REPEAT) {
                        last = Some((state, Instant::now()));
                        sink(Some(state));
                    }
                    std::thread::sleep(system::POLL);
                }
            }
        });
        Some(Self { ends, thread: Some(thread.ok()?) })
    }

    pub fn runs(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.ends.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
