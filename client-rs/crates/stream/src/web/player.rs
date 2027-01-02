//! The two players, which answer to the same calls: the one that the Go client
//! has for WebTransport and WebCodecs, its decoder in a worker of its own, and
//! one for WebRTC. Both work on every frame, so they are JavaScript.

use js_sys::{Function, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use web_sys::HtmlElement;

const SOURCES: [&str; 2] = [include_str!("../../../../../client/internal/webrtcweb/wt_player.js"), include_str!("rtc_player.js")];

#[wasm_bindgen]
extern "C" {
    pub type Player;
    #[wasm_bindgen(thread_local_v2, js_namespace = window, js_name = __usbridgeWT)]
    static WEB_TRANSPORT: Option<Player>;
    #[wasm_bindgen(thread_local_v2, js_namespace = window, js_name = __usbridgeRTC)]
    static WEB_RTC: Option<Player>;
    #[wasm_bindgen(method)]
    pub fn supported(this: &Player) -> bool;
    #[wasm_bindgen(method, js_name = hevcSupported)]
    pub fn hevc_supported(this: &Player) -> Promise;
    /// A canvas in place of the video element, where the browser can.
    #[wasm_bindgen(method, js_name = videoSurface)]
    pub fn surface(this: &Player, video: &HtmlElement) -> Surface;
    #[wasm_bindgen(method)]
    pub fn open(this: &Player, options: &Options, timeout_ms: u32) -> Promise;

    #[wasm_bindgen(extends = HtmlElement)]
    #[derive(Clone)]
    pub type Surface;
    #[wasm_bindgen(method, getter, js_name = videoWidth)]
    pub fn video_width(this: &Surface) -> u32;
    #[wasm_bindgen(method, getter, js_name = videoHeight)]
    pub fn video_height(this: &Surface) -> u32;
    #[wasm_bindgen(method, js_name = getVideoPlaybackQuality)]
    pub fn quality(this: &Surface) -> Quality;

    pub type Quality;
    #[wasm_bindgen(method, getter, js_name = totalVideoFrames)]
    pub fn frames(this: &Quality) -> f64;

    pub type Options;
    #[wasm_bindgen(method, setter)]
    pub fn set_url(this: &Options, url: &str);
    /// Takes an offer, and promises the answer.
    #[wasm_bindgen(method, setter)]
    pub fn set_offer(this: &Options, ask: &Function);
    #[wasm_bindgen(method, setter, js_name = certHash)]
    pub fn set_cert_hash(this: &Options, hash: &str);
    #[wasm_bindgen(method, setter)]
    pub fn set_hello(this: &Options, hello: &JsValue);
    #[wasm_bindgen(method, setter, js_name = videoEl)]
    pub fn set_video(this: &Options, video: &Surface);
    #[wasm_bindgen(method, setter, js_name = audioEl)]
    pub fn set_audio(this: &Options, audio: &HtmlElement);
    #[wasm_bindgen(method, setter, js_name = onState)]
    pub fn set_on_state(this: &Options, listener: &Function);

    /// An open stream.
    #[derive(Clone)]
    pub type Line;
    #[wasm_bindgen(method, getter)]
    pub fn welcome(this: &Line) -> Welcome;
    #[wasm_bindgen(method, js_name = sendInput)]
    pub fn send_input(this: &Line, packet: &Uint8Array) -> bool;
    #[wasm_bindgen(method, js_name = getStats)]
    pub fn stats(this: &Line) -> Figures;
    #[wasm_bindgen(method, js_name = createDataChannel)]
    pub fn channel(this: &Line, label: &str) -> super::channel::RawChannel;
    #[wasm_bindgen(method)]
    pub fn close(this: &Line);

    pub type Welcome;
    #[wasm_bindgen(method, getter)]
    pub fn codec(this: &Welcome) -> Option<String>;

    pub type Figures;
    #[wasm_bindgen(method, getter, js_name = framesReceived)]
    pub fn received(this: &Figures) -> f64;
    #[wasm_bindgen(method, getter, js_name = framesDecoded)]
    pub fn decoded(this: &Figures) -> f64;
    #[wasm_bindgen(method, getter, js_name = framesDropped)]
    pub fn dropped(this: &Figures) -> f64;
    #[wasm_bindgen(method, getter, js_name = bytesReceived)]
    pub fn bytes(this: &Figures) -> f64;
    #[wasm_bindgen(method, getter, js_name = decodeTimeMs)]
    pub fn decode_ms(this: &Figures) -> f64;
    #[wasm_bindgen(method, getter, js_name = rttMs)]
    pub fn rtt_ms(this: &Figures) -> f64;
    // WebRTC only: the other counts no packets.
    #[wasm_bindgen(method, getter, js_name = packetsReceived)]
    pub fn packets(this: &Figures) -> Option<f64>;
    #[wasm_bindgen(method, getter, js_name = packetsLost)]
    pub fn lost(this: &Figures) -> Option<f64>;
    #[wasm_bindgen(method, getter, js_name = jitterMs)]
    pub fn jitter_ms(this: &Figures) -> Option<f64>;
}

/// How the stream gets here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    WebTransport,
    WebRtc,
}

pub fn with<T>(kind: Kind, work: impl FnOnce(&Player) -> T) -> Option<T> {
    load();
    let player = match kind {
        Kind::WebTransport => &WEB_TRANSPORT,
        Kind::WebRtc => &WEB_RTC,
    };
    player.with(|player| player.as_ref().map(work))
}

/// Starts the scripts, once.
fn load() {
    thread_local! {
        static LOADED: () = {
            for source in SOURCES {
                if let Err(error) = Function::new_no_args(source).call0(&JsValue::NULL) {
                    tracing::error!(target: "video", ?error, "a player does not start");
                }
            }
        };
    }
    LOADED.with(|()| ());
}
