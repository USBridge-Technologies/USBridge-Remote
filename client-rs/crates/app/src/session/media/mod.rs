//! A running stream: the session, the window it is drawn in, and the input
//! going back.

#[cfg(not(target_arch = "wasm32"))]
mod system;
#[cfg(not(target_arch = "wasm32"))]
use system::Ends;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web::Ends;

use std::{sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};

use tokio::sync::OwnedMutexGuard;
use usbridge_core::{game::Pad, settings::{Codec, Nudge, StatsOverlay, VideoPreferences}};
use usbridge_rt::Instant;
use usbridge_stream::{Event, KeyAction, MouseButton, Network, RawHid, Session, SessionConfig, StartError, VideoFormats, Window, input::MouseEvent, pads::{self, Shape, rumble}, uplink::{Piece, Takes}, video::{Hole, Input, Look, Overlay, Rect, Stats, VideoBackend}};

use super::{choices::fit, frame::Frame, keyboard::{Held, Hotkey, Keyboard, Stroke, combination}, note, pads::Numbers, touch::Step, view::View};
use crate::{app::lock, tailnet::Forward};

const WHEEL_CLICK: i32 = 120;
/// The host's own measure of its screen, for which a nudge is a pixel or two.
const WHOLE: i32 = 32767;
const NUDGE: i32 = 40;
const NUDGE_LASTS: Duration = Duration::from_millis(30);
/// Left Shift.
const SHIFT: u8 = 0xA0;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("No graphics driver on this computer can show the video.")]
    NoWindow,
    #[error(transparent)]
    Start(#[from] StartError),
}

pub struct Request {
    pub config: SessionConfig,
    pub parent: Window,
    pub vsync: bool,
    pub smooth_gaps: bool,
    pub muted: bool,
    pub swap_win_alt: bool,
    /// The host begins with its cursor in the picture.
    pub remote_cursor: bool,
    pub kvm: bool,
    pub(super) frame: Frame,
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
    /// Where the video window is.
    area: Mutex<Rect>,
    /// The size that is streamed.
    picture: (u32, u32),
    frame: Frame,
    /// The video window shows the machine's screen alone, zoomed as `view`
    /// says, and draws a cursor for it.
    zooms: bool,
    view: Mutex<View>,
    local_cursor: AtomicBool,
    /// The last input that went to the host, of the user or a nudge.
    active: Mutex<Instant>,
    /// Where the mouse is there, in `WHOLE`ths, if it was placed.
    pointer: Mutex<Option<(i16, i16)>>,
    /// What the note over the picture says.
    graph: Mutex<Option<note::Graph>>,
    /// The mouse goes to the host as movement, not as a place.
    relative: AtomicBool,
    /// The host's cursor is in the picture now.
    remote_cursor: AtomicBool,
    kvm: bool,
    pads: Arc<Mutex<Numbers>>,
    ends: Ends,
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

fn codec_of(format: VideoFormats) -> &'static str {
    let all = |formats: &[VideoFormats]| formats.iter().fold(VideoFormats::empty(), |all, f| all | *f);
    let named = [
        ("H.264", all(&[VideoFormats::H264, VideoFormats::H264_444])),
        ("H.265", all(&[VideoFormats::HEVC, VideoFormats::HEVC_MAIN10, VideoFormats::HEVC_444, VideoFormats::HEVC_444_10])),
        ("AV1", all(&[VideoFormats::AV1, VideoFormats::AV1_MAIN10, VideoFormats::AV1_444, VideoFormats::AV1_444_10])),
        ("PyroWave", all(&[VideoFormats::PYROWAVE, VideoFormats::PYROWAVE_444, VideoFormats::PYROWAVE_HDR, VideoFormats::PYROWAVE_444_HDR])),
    ];
    named.into_iter().find(|(_, formats)| formats.intersects(format)).map_or("", |(name, _)| name)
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

/// One pixel until it is placed, and hidden until there is a picture.
fn window(request: &Request) -> Result<Overlay, MediaError> {
    let overlay = Overlay::new(request.parent, Rect { x: 0, y: 0, width: 16, height: 16 }, request.vsync).ok_or(MediaError::NoWindow)?;
    overlay.set_visible(false);
    overlay.set_smoothing(request.smooth_gaps);
    tracing::info!(target: "video", api = ?overlay.api(), gpu = overlay.gpu(), "video window ready");
    Ok(overlay)
}

/// Keeps what shakes a gamepad from the listener.
fn shaking(pads: Arc<Mutex<Numbers>>, listener: impl Fn(Event) + Send + Sync + 'static) -> impl Fn(Event) + Send + Sync + 'static {
    move |event| match event {
        Event::Rumble { pad, low, high } => {
            let owner = lock(&pads).owner(pad).map(str::to_owned);
            if let Some(id) = owner {
                rumble(&id, low, high);
            }
        }
        event => listener(event),
    }
}

impl Media {
    fn new(session: Session, overlay: Overlay, pads: Arc<Mutex<Numbers>>, request: Request) -> Self {
        session.set_muted(request.muted);
        let zooms = overlay.cut(request.frame.screen());
        Self {
            session,
            overlay,
            keyboard: Mutex::new(Keyboard::new(request.swap_win_alt)),
            area: Mutex::default(),
            picture: (request.video.width, request.video.height),
            frame: request.frame,
            zooms,
            view: Mutex::default(),
            local_cursor: AtomicBool::new(false),
            active: Mutex::new(Instant::now()),
            pointer: Mutex::default(),
            graph: Mutex::default(),
            relative: AtomicBool::new(false),
            remote_cursor: AtomicBool::new(request.remote_cursor),
            kvm: request.kvm,
            pads,
            ends: Ends::default(),
            _forward: request.forward,
            _turn: request.turn,
        }
    }

    /// To a place in the video window.
    fn point(&self, x: i32, y: i32) {
        let place = lock(&self.view).place((x as f32, y as f32));
        if let Some(place) = place {
            self.put(self.frame.for_host(place, self.zooms));
        }
    }

    /// To a place in what the host measures.
    fn put(&self, (x, y): (f32, f32)) {
        let part = |v: f32| (v.clamp(0.0, 1.0) * WHOLE as f32).round() as i16;
        let place = (part(x), part(y));
        self.session.place_mouse(place.0, place.1, (short(WHOLE), short(WHOLE)));
        *lock(&self.pointer) = Some(place);
    }

    /// Whether the picture can be zoomed, and has a cursor to move over it.
    pub fn zooms(&self) -> bool {
        self.zooms
    }

    fn show_view(&self) {
        if self.zooms {
            let view = lock(&self.view);
            let cursor = self.local_cursor.load(Ordering::Relaxed).then(|| self.frame.in_frame(view.cursor()));
            // Under the lock, so that an older one never comes last.
            self.overlay.set_look(Look { cursor, ..view.look() });
        }
    }

    /// Our own cursor, by so many logical pixels.
    pub fn move_cursor(&self, by: (f32, f32)) {
        self.note_activity();
        lock(&self.view).move_cursor(by);
        self.show_view();
        self.put_cursor();
    }

    fn put_cursor(&self) {
        let cursor = lock(&self.view).cursor();
        self.put(self.frame.for_host(cursor, true));
    }

    /// A button, where our own cursor is.
    pub fn press_cursor(&self, number: i32, pressed: bool) {
        self.note_activity();
        if let Some(button) = button(number) {
            self.put_cursor();
            self.session.mouse_button(button, pressed);
        }
    }

    /// A finger that is the mouse itself, in logical pixels of the picture's room.
    pub fn touch_at(&self, step: Step) {
        let scale = lock(&self.view).scale();
        self.mouse(step.scaled(scale));
    }

    /// See `View::zoom`.
    pub fn zoom(&self, by: f32, from: (f32, f32), to: (f32, f32)) {
        lock(&self.view).zoom(by, from, to);
        self.show_view();
    }

    fn note_activity(&self) {
        *lock(&self.active) = Instant::now();
    }

    /// For how long nothing was done on the host.
    pub fn idle(&self) -> Duration {
        lock(&self.active).elapsed()
    }

    /// Something the host takes for a user, and that changes nothing.
    pub async fn nudge(&self, how: Nudge) {
        self.note_activity();
        let pointer = *lock(&self.pointer);
        match how {
            Nudge::Shift => {
                self.session.key(SHIFT, KeyAction::Down, 1);
                usbridge_rt::sleep(NUDGE_LASTS).await;
                self.session.key(SHIFT, KeyAction::Up, 0);
            }
            Nudge::Mouse => match pointer.filter(|_| !self.relative.load(Ordering::Relaxed)) {
                Some((x, y)) => {
                    let aside = if i32::from(x) + NUDGE <= WHOLE { NUDGE } else { -NUDGE };
                    self.session.place_mouse(short(i32::from(x) + aside), y, (short(WHOLE), short(WHOLE)));
                    usbridge_rt::sleep(NUDGE_LASTS).await;
                    // Not over what the user did meanwhile.
                    if *lock(&self.pointer) == pointer {
                        self.session.place_mouse(x, y, (short(WHOLE), short(WHOLE)));
                    }
                }
                None => {
                    self.session.move_mouse(1, 0);
                    usbridge_rt::sleep(NUDGE_LASTS).await;
                    self.session.move_mouse(-1, 0);
                }
            },
        }
    }

    fn mouse(&self, input: Input) {
        self.note_activity();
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
        self.note_activity();
        match event {
            MouseEvent::Moved { dx, dy } => self.session.move_mouse(short(dx), short(dy)),
            MouseEvent::Button { button: number, pressed } => {
                if let Some(button) = button(number) {
                    self.session.mouse_button(button, pressed);
                }
            }
            MouseEvent::Scrolled { vertical, horizontal } => self.scroll(vertical, horizontal),
            #[cfg(target_arch = "wasm32")]
            MouseEvent::Lost => {}
        }
    }

    /// The mouse of an assistant: a place in parts of the picture, and a button
    /// to press or let go of there.
    pub fn assist(&self, (x, y): (f64, f64), button_there: Option<(u8, bool)>) {
        self.note_activity();
        self.put((x as f32, y as f32));
        if let Some((button, pressed)) = button_there.and_then(|(number, pressed)| Some((button(number.into())?, pressed))) {
            self.session.mouse_button(button, pressed);
        }
    }

    /// The host gets a gamepad with the first thing one does.
    pub fn pad(&self, who: &str, shape: Shape, pad: Pad) {
        // Held while it is sent: a pad's arrival goes before what it does.
        let mut pads = lock(&self.pads);
        let Some(told) = pads.tell(who, pad) else { return };
        if told.new {
            self.session.plug_pad(told.number, pads.all(), shape);
        }
        if told.changed && !told.new {
            self.note_activity();
        }
        let Pad { buttons, triggers, left, right } = pad;
        self.session.pad(told.number, pads.all(), pads::State { buttons, triggers, left, right });
    }

    pub fn unplug_pad(&self, who: &str) {
        self.keep_pads(|id| id != who);
    }

    /// The host loses all others.
    pub fn keep_pads(&self, stays: impl Fn(&str) -> bool) {
        let mut pads = lock(&self.pads);
        for number in 0..u16::BITS as u16 {
            if let Some(who) = pads.owner(number).filter(|id| !stays(id)).map(str::to_owned) && let Some(number) = pads.forget(&who) {
                self.session.unplug_pad(number, pads.all());
            }
        }
    }

    /// The devices of this computer the host has a place for.
    pub fn takes(&self) -> Takes {
        self.session.takes()
    }

    pub fn takes_tablets(&self) -> bool {
        self.session.supports_raw_hid()
    }

    /// Says something of a tablet to the host. Whether it went out.
    pub fn tablet(&self, what: RawHid, slot: u8, data: &[u8], reliable: bool) -> bool {
        if matches!(what, RawHid::Report(_)) {
            self.note_activity();
        }
        self.session.raw_hid(what, slot, data, reliable)
    }

    /// Whether it went out.
    pub fn send(&self, piece: Piece) -> bool {
        self.session.send(piece)
    }

    pub fn set_relative(&self, on: bool) {
        self.relative.store(on, Ordering::Relaxed);
    }

    fn send_keys(&self, strokes: &[Stroke]) {
        if !strokes.is_empty() {
            self.note_activity();
        }
        for stroke in strokes {
            self.session.key(stroke.key, if stroke.pressed { KeyAction::Down } else { KeyAction::Up }, stroke.modifiers);
        }
    }

    pub fn key(&self, key: u8, pressed: bool) -> Option<Hotkey> {
        let mut keyboard = lock(&self.keyboard);
        let outcome = keyboard.stroke(key, pressed);
        // Sent under the lock, so strokes from two threads keep their order.
        self.send_keys(&outcome.strokes);
        outcome.hotkey
    }

    /// A key of the keyboard on the screen.
    pub fn press(&self, key: u8, pressed: bool) {
        let mut keyboard = lock(&self.keyboard);
        let strokes = keyboard.press(key, pressed);
        self.send_keys(&strokes);
    }

    pub fn held(&self) -> Held {
        lock(&self.keyboard).held()
    }

    /// Enters what a key writes here. Returns whether it goes that way.
    pub fn types(&self, text: &str) -> bool {
        let strokes = lock(&self.keyboard).types(text);
        if let Some(strokes) = &strokes {
            self.send_keys(strokes);
            if !text.is_empty() {
                self.text(text);
            }
        }
        strokes.is_some()
    }

    /// Whether a key is kept from the system in full screen. What writes goes
    /// on to the window, which knows the layout.
    pub fn grabs(&self, key: u8) -> bool {
        let keyboard = lock(&self.keyboard);
        !keyboard.characters || keyboard.is_for_system(key)
    }

    pub fn press_together(&self, keys: &[u8]) {
        self.release_keys();
        self.send_keys(&combination(keys));
    }

    pub fn release_keys(&self) {
        let mut keyboard = lock(&self.keyboard);
        let strokes = keyboard.release_all();
        self.send_keys(&strokes);
    }

    pub fn set_keyboard(&self, change: impl FnOnce(&mut Keyboard)) {
        change(&mut lock(&self.keyboard));
    }

    pub fn text(&self, text: &str) {
        self.note_activity();
        self.session.text(text);
    }

    pub fn set_muted(&self, muted: bool) {
        self.session.set_muted(muted);
    }

    pub fn show_local_cursor(&self, shown: bool) {
        self.overlay.set_cursor_visible(shown);
        self.local_cursor.store(shown, Ordering::Relaxed);
        self.show_view();
    }

    /// The streamer has no call for it, only a combination that switches it.
    /// A KVM would type that on the computer it is plugged into.
    pub fn show_remote_cursor(&self, shown: bool) {
        if !self.kvm && self.remote_cursor.swap(shown, Ordering::Relaxed) != shown {
            // Ctrl+Alt+Shift+N.
            self.press_together(&[0xA2, 0xA4, 0xA0, b'N']);
        }
    }

    pub fn is_kvm(&self) -> bool {
        self.kvm
    }

    /// Whether the mouse over the picture is not the app's.
    pub fn takes_pointer(&self) -> bool {
        self.overlay.takes_pointer()
    }

    /// The mouse, at a place in the app's window.
    pub fn pointer(&self, input: Input) {
        if !self.relative.load(Ordering::Relaxed) {
            self.touch(input);
        }
    }

    /// The wheel over the app's window, in 120ths of a click.
    pub fn wheel(&self, vertical: i32, horizontal: i32) {
        if !self.relative.load(Ordering::Relaxed) {
            self.note_activity();
            self.session.scroll(short(vertical), short(horizontal));
        }
    }

    /// Fits the picture into `room`, or hides it. `covers` are the parts
    /// menus are drawn in. All in physical pixels of the window, of which
    /// `scale` are one of the desktop's.
    pub fn arrange(&self, room: Option<Rect>, covers: &[Hole], scale: f32) {
        self.overlay.set_scale(scale);
        let Some(room) = room else { return self.overlay.set_visible(false) };
        let (x, y, width, height) = fit((room.x, room.y, room.width, room.height), self.frame.shown(self.zooms));
        let area = if self.zooms { room } else { Rect { x, y, width, height } };
        if std::mem::replace(&mut *lock(&self.area), area) != area {
            self.overlay.place(area);
        }
        lock(&self.view).arrange((area.width, area.height), (width, height), scale);
        self.show_view();
        let holes: Vec<_> = covers.iter().map(|hole| Hole { area: Rect { x: hole.area.x - area.x, y: hole.area.y - area.y, ..hole.area }, ..*hole }).collect();
        self.overlay.set_holes(&holes);
        self.overlay.set_visible(true);
    }

    pub fn stats(&self) -> Stats {
        self.overlay.stats()
    }

    pub fn network(&self) -> Network {
        self.session.network()
    }

    /// What is streamed: the codec the host settled on, and the size.
    pub fn stream(&self) -> (&'static str, (u32, u32)) {
        (codec_of(self.session.format()), self.picture)
    }

    /// The GPU this computer draws the picture with.
    pub fn gpu(&self) -> String {
        self.overlay.gpu()
    }

    /// Adds a tick to the net graph, made with `start` when it has none, and
    /// draws it if it is shown.
    pub fn add_sample(&self, sample: note::Sample, start: impl FnOnce() -> note::Graph, look: &StatsOverlay) {
        let (codec, size) = self.stream();
        {
            let mut held = lock(&self.graph);
            let graph = held.get_or_insert_with(start);
            // Settled once the host has answered.
            (graph.codec, graph.size) = (codec, size);
            graph.push(sample);
        }
        self.show_figures(look);
    }

    /// The frame rate of the last second.
    pub fn fps(&self) -> f64 {
        lock(&self.graph).as_ref().map_or(0.0, note::Graph::fps)
    }

    /// Red, green, blue and alpha of a picture that covers the video.
    pub fn set_marks(&self, marks: Option<(&[u8], u32, u32)>) {
        self.overlay.set_marks(marks);
    }

    /// Draws them once more, in another size or not at all.
    pub fn show_figures(&self, look: &StatsOverlay) {
        let graph = lock(&self.graph);
        let picture = graph.as_ref().filter(|_| look.shown).map(|g| note::draw(g, look.background));
        self.overlay.set_note(picture.as_deref(), look.size as f32 / 100.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codec_has_the_name_of_its_family() {
        assert_eq!([VideoFormats::H264, VideoFormats::HEVC_444_10, VideoFormats::AV1, VideoFormats::PYROWAVE_HDR, VideoFormats::empty()].map(codec_of), ["H.264", "H.265", "AV1", "PyroWave", ""]);
    }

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
