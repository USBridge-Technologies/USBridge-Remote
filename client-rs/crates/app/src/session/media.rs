//! A running stream: the session, the window it is drawn in, and the input
//! going back.

use std::{sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}}, thread::JoinHandle, time::Duration};

use tokio::sync::OwnedMutexGuard;
use usbridge_core::settings::{Codec, VideoPreferences};
use usbridge_stream::{Event, KeyAction, MouseButton, Session, SessionConfig, StartError, VideoFormats, input::MouseEvent, video::{Hole, Input, Overlay, Rect, Stats, VideoBackend, hdr_supported}};
use usbridge_tailnet::Forward;

use super::{choices::fit, keyboard::{Hotkey, Keyboard, Stroke, combination}};
use crate::app::lock;

/// The window's thread queues what the mouse does; this is how late it may
/// reach the host.
const INPUT_POLL: Duration = Duration::from_millis(1);
const WHEEL_CLICK: i32 = 120;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("No graphics driver on this computer can show the video.")]
    NoWindow,
    #[error(transparent)]
    Start(#[from] StartError),
}

pub struct Request {
    pub config: SessionConfig,
    pub parent: usize,
    pub vsync: bool,
    pub smooth_gaps: bool,
    pub muted: bool,
    pub swap_win_alt: bool,
    pub video: VideoPreferences,
    pub forward: Option<Forward>,
    /// Held until all of this is gone: the library runs one stream at a time.
    pub turn: OwnedMutexGuard<()>,
}

/// Dropping it waits for the stream to end: not for the UI thread. Fields go
/// in this order.
pub struct Media {
    session: Session,
    overlay: Overlay,
    keyboard: Mutex<Keyboard>,
    area: Mutex<Rect>,
    picture: (u32, u32),
    /// The mouse goes to the host as movement, not as a place.
    relative: AtomicBool,
    stopping: AtomicBool,
    input: Mutex<Option<JoinHandle<()>>>,
    _forward: Option<Forward>,
    _turn: OwnedMutexGuard<()>,
}

/// H.264 and PyroWave stay in the list only when asked for: the host takes
/// the best it can of what is offered.
pub fn formats(video: &VideoPreferences, hdr_screen: bool) -> VideoFormats {
    let (full, hdr) = (video.color_444, video.hdr && hdr_screen);
    let with = |on: bool, format: VideoFormats| if on { format } else { VideoFormats::empty() };
    match video.codec {
        Codec::H264 => VideoFormats::H264,
        Codec::H265 => match (full, hdr) {
            (true, true) => VideoFormats::HEVC_444_10 | VideoFormats::HEVC_MAIN10 | VideoFormats::HEVC_444,
            (true, false) => VideoFormats::HEVC_444,
            (false, true) => VideoFormats::HEVC_MAIN10,
            (false, false) => VideoFormats::HEVC,
        },
        Codec::Av1 => VideoFormats::AV1 | with(hdr, VideoFormats::AV1_MAIN10),
        Codec::PyroWave => {
            VideoFormats::PYROWAVE
                | VideoFormats::H264
                | with(full, VideoFormats::PYROWAVE_444)
                | with(hdr, VideoFormats::PYROWAVE_HDR)
                | with(full && hdr, VideoFormats::PYROWAVE_444_HDR)
        }
    }
}

fn button(number: i32) -> Option<MouseButton> {
    Some(match number {
        1 => MouseButton::Left,
        2 => MouseButton::Middle,
        3 => MouseButton::Right,
        4 => MouseButton::Back,
        5 => MouseButton::Forward,
        _ => return None,
    })
}

fn short(value: i32) -> i16 {
    value.clamp(i16::MIN.into(), i16::MAX.into()) as i16
}

fn forward_mouse(media: &Weak<Media>, touched: impl Fn()) {
    while let Some(media) = media.upgrade().filter(|m| !m.stopping.load(Ordering::Acquire)) {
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
        // One pixel until it is placed, and hidden until there is a picture.
        let overlay = Overlay::new(request.parent, Rect { x: 0, y: 0, width: 16, height: 16 }, request.vsync).ok_or(MediaError::NoWindow)?;
        overlay.set_visible(false);
        overlay.set_smoothing(request.smooth_gaps);
        tracing::info!(target: "video", api = ?overlay.api(), gpu = overlay.gpu(), "video window ready");
        request.config.formats = formats(&request.video, hdr_supported());
        let session = Session::start(&request.config, listener)?;
        session.set_muted(request.muted);
        let media = Arc::new(Self {
            session,
            overlay,
            keyboard: Mutex::new(Keyboard::new(request.swap_win_alt)),
            area: Mutex::default(),
            picture: (request.video.width, request.video.height),
            relative: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            input: Mutex::default(),
            _forward: request.forward,
            _turn: request.turn,
        });
        let thread = std::thread::Builder::new().name("video input".into()).spawn({
            // Weak, so a stream nobody waits for any more ends.
            let media = Arc::downgrade(&media);
            move || forward_mouse(&media, touched)
        });
        *lock(&media.input) = thread.ok();
        Ok(media)
    }

    /// Ends the stream, which takes up to a few seconds.
    pub fn stop(mut self: Arc<Self>) {
        self.release_keys();
        self.stopping.store(true, Ordering::Release);
        self.overlay.set_visible(false);
        let thread = lock(&self.input).take();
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

    fn point(&self, x: i32, y: i32) {
        let area = *lock(&self.area);
        if area.width > 0 && area.height > 0 {
            let inside = |v: i32, size: i32| short(v.clamp(0, size - 1));
            self.session.place_mouse(inside(x, area.width), inside(y, area.height), (short(area.width), short(area.height)));
        }
    }

    fn mouse(&self, input: Input) {
        match input {
            Input::Moved { x, y } => self.point(x, y),
            Input::Pressed { button: 4, .. } => self.scroll(1, 0),
            Input::Pressed { button: 5, .. } => self.scroll(-1, 0),
            Input::Pressed { button: 6, .. } => self.scroll(0, 1),
            Input::Pressed { button: 7, .. } => self.scroll(0, -1),
            Input::Released { button: 4..=7, .. } => {}
            Input::Pressed { x, y, button: number } | Input::Released { x, y, button: number } => {
                // The window numbers its side buttons after the wheel's four.
                let number = if number >= 8 { number - 4 } else { number };
                if let Some(button) = button(number) {
                    self.point(x, y);
                    self.session.mouse_button(button, matches!(input, Input::Pressed { .. }));
                }
            }
            Input::KeyDown(_) | Input::KeyUp(_) | Input::FocusLost => {}
        }
    }

    /// The same for a place in the app's window, not the video's.
    pub fn touch(&self, input: Input) {
        let area = *lock(&self.area);
        let inside = |x: i32, y: i32| (x - area.x, y - area.y);
        self.mouse(match input {
            Input::Moved { x, y } => { let (x, y) = inside(x, y); Input::Moved { x, y } }
            Input::Pressed { x, y, button } => { let (x, y) = inside(x, y); Input::Pressed { x, y, button } }
            Input::Released { x, y, button } => { let (x, y) = inside(x, y); Input::Released { x, y, button } }
            other => other,
        });
    }

    fn scroll(&self, vertical: i32, horizontal: i32) {
        self.session.scroll(short(vertical * WHEEL_CLICK), short(horizontal * WHEEL_CLICK));
    }

    pub fn captured(&self, event: MouseEvent) {
        match event {
            MouseEvent::Moved { dx, dy } => self.session.move_mouse(short(dx), short(dy)),
            MouseEvent::Button { button: number, pressed } => {
                if let Some(button) = button(number) {
                    self.session.mouse_button(button, pressed);
                }
            }
            MouseEvent::Scrolled { vertical, horizontal } => self.scroll(vertical, horizontal),
        }
    }

    pub fn set_relative(&self, on: bool) {
        self.relative.store(on, Ordering::Relaxed);
    }

    fn send(&self, strokes: &[Stroke]) {
        for stroke in strokes {
            self.session.key(stroke.key, if stroke.pressed { KeyAction::Down } else { KeyAction::Up }, stroke.modifiers);
        }
    }

    pub fn key(&self, key: u8, pressed: bool) -> Option<Hotkey> {
        let mut keyboard = lock(&self.keyboard);
        let outcome = keyboard.stroke(key, pressed);
        // Sent under the lock, so strokes from two threads keep their order.
        self.send(&outcome.strokes);
        outcome.hotkey
    }

    pub fn press_together(&self, keys: &[u8]) {
        self.release_keys();
        self.send(&combination(keys));
    }

    pub fn release_keys(&self) {
        let mut keyboard = lock(&self.keyboard);
        let strokes = keyboard.release_all();
        self.send(&strokes);
    }

    pub fn set_keyboard(&self, change: impl FnOnce(&mut Keyboard)) {
        change(&mut lock(&self.keyboard));
    }

    pub fn text(&self, text: &str) {
        self.session.text(text);
    }

    pub fn set_muted(&self, muted: bool) {
        self.session.set_muted(muted);
    }

    pub fn set_cursor_visible(&self, visible: bool) {
        self.overlay.set_cursor_visible(visible);
    }

    /// Fits the picture into `room`, or hides it. `cover` is the part a menu
    /// is drawn in. All in physical pixels of the window.
    pub fn arrange(&self, room: Option<Rect>, cover: Option<Hole>) {
        let Some(room) = room else { return self.overlay.set_visible(false) };
        let (x, y, width, height) = fit((room.x, room.y, room.width, room.height), self.picture);
        let area = Rect { x, y, width, height };
        if std::mem::replace(&mut *lock(&self.area), area) != area {
            self.overlay.place(area);
        }
        let hole = cover.map(|hole| Hole { area: Rect { x: hole.area.x - x, y: hole.area.y - y, ..hole.area }, ..hole });
        self.overlay.set_holes(hole.as_slice());
        self.overlay.set_visible(true);
    }

    pub fn stats(&self) -> Stats {
        self.overlay.stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_match_what_the_go_client_offers() {
        let video = |codec, color_444, hdr| VideoPreferences { codec, color_444, hdr, ..Default::default() };
        let bits = |codec, full, hdr| formats(&video(codec, full, hdr), true).bits();
        assert_eq!(bits(Codec::H265, true, true), 0x0E00);
        assert_eq!((bits(Codec::H265, true, false), bits(Codec::H265, false, true), bits(Codec::H265, false, false)), (0x0400, 0x0200, 0x0100));
        assert_eq!((bits(Codec::Av1, false, true), bits(Codec::Av1, false, false)), (0x3000, 0x1000));
        assert_eq!((bits(Codec::PyroWave, true, true), bits(Codec::PyroWave, false, false)), (0xF0001, 0x10001));
        assert_eq!(bits(Codec::H264, true, true), 1);
        assert_eq!(formats(&video(Codec::H265, false, true), false), VideoFormats::HEVC, "no HDR without a screen for it");
    }
}
