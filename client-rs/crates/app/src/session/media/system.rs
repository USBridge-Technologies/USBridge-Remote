//! Starts and ends the stream, and has a thread for the mouse over it.

use std::{sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}}, thread::JoinHandle, time::Duration};

use usbridge_stream::{Event, Session, video::{Input, VideoBackend, hdr_supported}};

use super::{Media, MediaError, Request, formats, shaking, window};
use crate::{app::lock, session::pads::Numbers};

/// The window's thread queues what the mouse does; this is how late it may
/// reach the host.
const INPUT_POLL: Duration = Duration::from_millis(1);

/// What has to end before the rest does.
#[derive(Default)]
pub(super) struct Ends {
    stopping: AtomicBool,
    input: Mutex<Option<JoinHandle<()>>>,
}

fn forward_mouse(media: &Weak<Media>, touched: impl Fn()) {
    while let Some(media) = media.upgrade().filter(|m| !m.ends.stopping.load(Ordering::Acquire)) {
        while let Some(input) = media.overlay.next_input() {
            if matches!(input, Input::Pressed { button: 1..=3, .. }) {
                touched();
            }
            // Captured movement comes from elsewhere, and so do its clicks.
            if !media.relative.load(Ordering::Relaxed) {
                media.mouse(input);
            }
        }
        drop(media);
        std::thread::sleep(INPUT_POLL);
    }
}

impl Media {
    /// Takes seconds. `touched` hears of clicks on the video.
    pub fn start(mut request: Request, listener: impl Fn(Event) + Send + Sync + 'static, touched: impl Fn() + Send + 'static) -> Result<Arc<Self>, MediaError> {
        let overlay = window(&request)?;
        request.config.formats = formats(&request.video, hdr_supported());
        let pads = Arc::new(Mutex::new(Numbers::default()));
        let listener = shaking(pads.clone(), listener);
        let session = Session::start(&request.config, listener)?;
        let media = Arc::new(Self::new(session, overlay, pads, request));
        let thread = std::thread::Builder::new().name("video input".into()).spawn({
            // Weak, so a stream nobody waits for any more ends.
            let media = Arc::downgrade(&media);
            move || forward_mouse(&media, touched)
        });
        *lock(&media.ends.input) = thread.ok();
        Ok(media)
    }

    /// Ends the stream, which takes up to a few seconds.
    pub fn stop(mut self: Arc<Self>) {
        self.release_keys();
        self.ends.stopping.store(true, Ordering::Release);
        self.overlay.set_visible(false);
        self.set_marks(None);
        let thread = lock(&self.ends.input).take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
        // The UI may hold it for a moment.
        loop {
            match Arc::try_unwrap(self) {
                Ok(media) => return drop(media),
                Err(shared) => self = shared,
            }
            std::thread::sleep(INPUT_POLL);
        }
    }
}
