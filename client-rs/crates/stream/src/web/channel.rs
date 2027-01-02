//! Something else that goes along with the stream, named by its label.

use send_wrapper::SendWrapper;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use web_sys::{Event, EventTarget};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(extends = EventTarget)]
    pub type RawChannel;
    #[wasm_bindgen(method, catch)]
    fn send(this: &RawChannel, text: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(method, catch, js_name = send)]
    fn send_bytes(this: &RawChannel, bytes: &js_sys::Uint8Array) -> Result<(), JsValue>;
    #[wasm_bindgen(method)]
    fn close(this: &RawChannel);

    #[wasm_bindgen(extends = RawChannel)]
    type WebSocket;
    #[wasm_bindgen(constructor, catch)]
    fn new(url: &str) -> Result<WebSocket, JsValue>;
    #[wasm_bindgen(method, setter, js_name = binaryType)]
    fn set_binary_type(this: &WebSocket, kind: &str);

    #[wasm_bindgen(extends = Event)]
    type Message;
    #[wasm_bindgen(method, getter)]
    fn data(this: &Message) -> JsValue;
}

enum News {
    Open,
    Message(Vec<u8>),
    Over,
}

/// Messages, each whole. Dropping it closes the channel.
pub struct Channel {
    raw: SendWrapper<(RawChannel, [Closure<dyn FnMut(Event)>; 4])>,
    news: UnboundedReceiver<News>,
}

impl Channel {
    /// To a server of web sockets, which may send its text as bytes.
    pub fn connect(url: &str) -> impl Future<Output = Option<Self>> + use<> {
        let raw = WebSocket::new(url).inspect(|raw| raw.set_binary_type("arraybuffer")).ok();
        usbridge_rt::local(async move { Self::open(raw?.unchecked_into()).await })
    }

    /// `None` when the other end has nobody for it.
    pub(super) async fn open(raw: RawChannel) -> Option<Self> {
        let (tell, news) = unbounded_channel();
        let on = |name: &str, what: fn(&Event) -> News| {
            let tell = tell.clone();
            let call = Closure::new(move |event: Event| {
                let _ = tell.send(what(&event));
            });
            let _ = raw.add_event_listener_with_callback(name, AsRef::<JsValue>::as_ref(&call).unchecked_ref());
            call
        };
        // WebRTC tells text and bytes apart.
        let message = |event: &Event| {
            let data = event.unchecked_ref::<Message>().data();
            News::Message(data.as_string().map_or_else(|| js_sys::Uint8Array::new(&data).to_vec(), String::into_bytes))
        };
        let calls = [on("open", |_| News::Open), on("message", message), on("error", |_| News::Over), on("close", |_| News::Over)];
        let mut this = Self { raw: SendWrapper::new((raw, calls)), news };
        matches!(this.news.recv().await, Some(News::Open)).then_some(this)
    }

    /// `None` once it is closed.
    pub async fn next(&mut self) -> Option<String> {
        self.next_bytes().await.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The same for what is no text.
    pub async fn next_bytes(&mut self) -> Option<Vec<u8>> {
        match self.news.recv().await? {
            News::Message(bytes) => Some(bytes),
            News::Open | News::Over => None,
        }
    }

    /// Whether it went out.
    pub fn send(&self, text: &str) -> bool {
        self.raw.0.send(text).is_ok()
    }

    pub fn send_bytes(&self, bytes: &[u8]) -> bool {
        self.raw.0.send_bytes(&js_sys::Uint8Array::from(bytes)).is_ok()
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        let (raw, calls) = &*self.raw;
        for (name, call) in ["open", "message", "error", "close"].into_iter().zip(calls) {
            let _ = raw.remove_event_listener_with_callback(name, AsRef::<JsValue>::as_ref(call).unchecked_ref());
        }
        raw.close();
    }
}
