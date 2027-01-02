//! Streams in a browser, which speaks WebTransport or WebRTC and not
//! GameStream.

mod channel;
mod player;

use std::{cell::{Cell, RefCell}, pin::Pin, rc::Rc, sync::Arc, time::Duration};

use js_sys::{Reflect, Uint8Array};
use send_wrapper::SendWrapper;
use serde::Serialize;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;

use crate::{packets, pads::{Shape, State}, uplink::{Piece, Takes}, video::{Overlay, web::document}, words::{Event, KeyAction, MouseButton, Network, RawHid, VideoFormats}};
pub use channel::Channel;
pub(crate) use player::{Kind, Surface, with};

const TIMEOUT: Duration = Duration::from_secs(5);

/// Sends an offer and the codec that is wanted to the streamer, and returns its
/// answer or what went wrong.
pub type Ask = Arc<dyn Fn(String, &'static str) -> Pin<Box<dyn Future<Output = Result<String, String>> + Send>> + Send + Sync>;

/// How to get to the streamer.
#[derive(Clone)]
pub enum Way {
    WebTransport {
        /// With the signature in it.
        url: String,
        /// Of the streamer's certificate, by which the browser knows it.
        cert_hash: String,
    },
    /// In every browser.
    WebRtc(Ask),
}

impl Way {
    fn kind(&self) -> Kind {
        match self {
            Self::WebTransport { .. } => Kind::WebTransport,
            Self::WebRtc(_) => Kind::WebRtc,
        }
    }
}

/// Chrome and Edge, and only on a page with https.
pub fn has_web_transport() -> bool {
    with(Kind::WebTransport, player::Player::supported).unwrap_or(false)
}

pub struct SessionConfig {
    /// Tried one after the other.
    pub ways: Vec<Way>,
    /// Of these the browser takes H.264 and H.265.
    pub formats: VideoFormats,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub show_cursor: bool,
}

#[derive(Serialize)]
struct Hello {
    bitrate_kbps: u32,
    fps: u32,
    codec: &'static str,
    display_cursor: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("This browser can show the stream neither with WebTransport nor with WebRTC.")]
    Browser,
    #[error("The stream could not start: {0}")]
    Failed(String),
}

/// What `next_frame` gives: rows of red, green, blue and alpha without gaps.
#[derive(Debug, PartialEq)]
pub struct Sample {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

/// What is shown now, as the browser has no way to wait for the next one.
pub fn next_frame(_within: Duration) -> Option<Arc<Sample>> {
    crate::video::web::picture().map(Arc::new)
}

/// A start that is given up is simply dropped here.
pub fn interrupt() {}

/// An open stream, before it has a session.
#[derive(Clone)]
pub struct Line(Rc<player::Line>);

impl Line {
    pub(crate) fn stats(&self) -> player::Figures {
        self.0.stats()
    }
}

/// A running stream. Dropping it ends the stream.
pub struct Session(SendWrapper<Inner>);

struct Inner {
    line: Line,
    format: VideoFormats,
    audio: web_sys::HtmlAudioElement,
    /// Set before this end closes it, which is no news.
    closing: Rc<Cell<bool>>,
    _on_state: Closure<dyn FnMut(String, String)>,
    _on_offer: Option<Closure<dyn FnMut(String) -> js_sys::Promise>>,
}

/// The text of an error from JavaScript.
fn text_of(error: &JsValue) -> String {
    let message = Reflect::get(error, &"message".into()).ok().and_then(|m| m.as_string());
    message.or_else(|| error.as_string()).unwrap_or_else(|| "unknown error".into())
}

/// Whether the browser decodes H.265.
async fn takes_hevc(kind: Kind) -> bool {
    let Some(asked) = with(kind, player::Player::hevc_supported) else { return false };
    JsFuture::from(asked).await.is_ok_and(|answer| answer.is_truthy())
}

impl Session {
    /// Connects, and has the picture drawn in `overlay`.
    pub async fn open(config: &SessionConfig, overlay: &Overlay, listener: impl Fn(Event) + 'static) -> Result<Self, StartError> {
        let listener = Rc::new(listener);
        let mut problem = StartError::Browser;
        for way in &config.ways {
            if !with(way.kind(), player::Player::supported).unwrap_or(false) {
                continue;
            }
            match Self::go(way, config, overlay, listener.clone()).await {
                Ok(session) => {
                    tracing::info!(target: "video", way = ?way.kind(), format = ?session.format(), "the stream is open");
                    return Ok(session);
                }
                Err(error) => {
                    tracing::warn!(target: "video", way = ?way.kind(), %error, "this way does not work");
                    problem = error;
                }
            }
        }
        Err(problem)
    }

    async fn go(way: &Way, config: &SessionConfig, overlay: &Overlay, listener: Rc<impl Fn(Event) + 'static>) -> Result<Self, StartError> {
        let kind = way.kind();
        let failed = |error: JsValue| StartError::Failed(text_of(&error));
        let hevc = config.formats.intersects(VideoFormats::HEVC | VideoFormats::HEVC_MAIN10 | VideoFormats::HEVC_444 | VideoFormats::HEVC_444_10) && takes_hevc(kind).await;
        let codec = if hevc { "h265" } else { "h264" };
        let hello = Hello { bitrate_kbps: config.bitrate_kbps, fps: config.fps, codec, display_cursor: config.show_cursor };
        let hello = serde_json::to_string(&hello).expect("plain data");

        let closing = Rc::new(Cell::new(false));
        let on_state = Closure::<dyn FnMut(String, String)>::new({
            let closing = closing.clone();
            move |state: String, detail: String| {
                if !closing.get() {
                    tracing::info!(target: "video", state, detail, "the stream is over");
                    // Another page took it over, or it broke off.
                    listener(Event::Ended { error: if state == "failed" { -1 } else { 0 } });
                }
            }
        });
        let audio: web_sys::HtmlAudioElement = document().create_element("audio").map_err(failed)?.unchecked_into();
        let options: player::Options = js_sys::Object::new().unchecked_into();
        let on_offer = match way {
            Way::WebTransport { url, cert_hash } => {
                options.set_url(url);
                options.set_cert_hash(cert_hash);
                None
            }
            Way::WebRtc(ask) => {
                let ask = ask.clone();
                let call = Closure::<dyn FnMut(String) -> js_sys::Promise>::new(move |offer| {
                    let answer = ask(offer, codec);
                    wasm_bindgen_futures::future_to_promise(async move { answer.await.map(JsValue::from).map_err(|e| js_sys::Error::new(&e).into()) })
                });
                options.set_offer(call.as_ref().unchecked_ref());
                Some(call)
            }
        };
        options.set_hello(&js_sys::JSON::parse(&hello).map_err(failed)?);
        options.set_video(&overlay.surface(kind).ok_or(StartError::Browser)?);
        options.set_audio(&audio);
        options.set_on_state(on_state.as_ref().unchecked_ref());

        let opening = with(kind, |player| player.open(&options, TIMEOUT.as_millis() as u32)).ok_or(StartError::Browser)?;
        let line: player::Line = JsFuture::from(opening).await.map_err(failed)?.unchecked_into();
        let format = if line.welcome().codec().as_deref() == Some("h265") { VideoFormats::HEVC } else { VideoFormats::H264 };
        let line = Line(Rc::new(line));
        overlay.follow(line.clone());
        Ok(Self(SendWrapper::new(Inner { line, format, audio, closing, _on_state: on_state, _on_offer: on_offer })))
    }

    /// At once, whoever still holds the session.
    pub fn close(&self) {
        self.0.end();
    }

    pub fn format(&self) -> VideoFormats {
        self.0.format
    }

    /// With WebTransport the browser counts frames, each of which is a stream
    /// of its own.
    pub fn network(&self) -> Network {
        let figures = self.0.line.stats();
        let rtt = figures.rtt_ms();
        let packets = figures.packets().unwrap_or_else(|| figures.received()) as u32;
        Network {
            rtt_ms: (rtt > 0.0).then_some(rtt.ceil() as u32),
            packets,
            video: packets,
            lost: figures.lost().unwrap_or_default() as u32,
            jitter_us: (figures.jitter_ms().unwrap_or_default() * 1000.0) as u64,
            bytes: Some(figures.bytes() as u64),
            ..Default::default()
        }
    }

    pub fn set_muted(&self, muted: bool) {
        self.0.audio.set_muted(muted);
    }

    pub fn supports_raw_hid(&self) -> bool {
        false
    }

    pub fn raw_hid(&self, _what: RawHid, _slot: u8, _data: &[u8], _reliable: bool) -> bool {
        false
    }

    /// Nothing of this computer is captured here yet.
    pub fn takes(&self) -> Takes {
        Takes::empty()
    }

    pub fn send(&self, _piece: Piece) -> bool {
        false
    }

    /// What goes along with the stream under this label.
    pub fn channel(&self, label: &str) -> impl Future<Output = Option<Channel>> + Send + use<> {
        usbridge_rt::local(Channel::open(self.0.line.0.channel(label)))
    }

    fn input(&self, packet: &[u8]) {
        self.0.line.0.send_input(&Uint8Array::from(packet));
    }

    /// `key` is a Windows virtual-key code; `modifiers` are Limelight's flags.
    pub fn key(&self, key: u8, action: KeyAction, modifiers: u8) {
        self.input(&packets::key(key, action, modifiers));
    }

    pub fn text(&self, text: &str) {
        self.input(&packets::text(text));
    }

    pub fn move_mouse(&self, dx: i16, dy: i16) {
        self.input(&packets::move_mouse(dx, dy));
    }

    /// A position within a picture of `size`.
    pub fn place_mouse(&self, x: i16, y: i16, size: (i16, i16)) {
        self.input(&packets::place_mouse(x, y, size));
    }

    pub fn mouse_button(&self, button: MouseButton, pressed: bool) {
        self.input(&packets::mouse_button(button, pressed));
    }

    /// In 120ths of a wheel click; up and right are positive.
    pub fn scroll(&self, vertical: i16, horizontal: i16) {
        if vertical != 0 {
            self.input(&packets::scroll(vertical));
        }
        if horizontal != 0 {
            self.input(&packets::scroll_sideways(horizontal));
        }
    }

    /// Tells the host of a gamepad.
    pub fn plug_pad(&self, number: u8, _all: u16, shape: Shape) {
        self.input(&packets::plug_pad(number, shape));
    }

    /// `all` has a bit for each one there is.
    pub fn pad(&self, number: u8, all: u16, state: State) {
        self.input(&packets::pad(number, all, state));
    }

    /// `all` is what stays.
    pub fn unplug_pad(&self, number: u8, all: u16) {
        self.pad(number, all, State::default());
    }
}

impl Inner {
    fn end(&self) {
        if !self.closing.replace(true) {
            self.line.0.close();
            let _ = self.audio.pause();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.end();
    }
}

thread_local! {
    /// The stream whose picture is on the page, for those who look at it.
    pub(crate) static SHOWN: RefCell<Option<Surface>> = const { RefCell::new(None) };
}
