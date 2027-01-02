//! A thread for each gamepad that is in use.

use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, thread::JoinHandle, time::Instant};

use super::{REPEAT, State, system};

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
