//! What the browser does for a page.

pub use usbridge_stream::input::{KeyGrab, MouseCapture};
use wasm_bindgen::{JsCast, JsValue};

mod camera;
mod clipboard;
mod files;

pub use camera::scan_qr;
pub use clipboard::{clipboard, copy_text, read_text};
pub use files::pick;

pub use super::{game_layer::*, keys::{on_window_event, window_handle}};

pub fn fullscreen_changed(_window: &crate::ui::AppWindow, _on: bool) {}

pub const SCANS_QR: bool = true;
pub const SCANS_IN_DIALOG: bool = true;
/// A page cannot ask a KVM for its token.
pub const SETS_UP_OVER_USB: bool = false;

/// They have no path: `pick` gives the files themselves.
pub const PICKS_FILES: bool = true;

fn text_of(error: &JsValue) -> String {
    let message = js_sys::Reflect::get(error, &"message".into()).ok().and_then(|m| m.as_string());
    message.unwrap_or_else(|| format!("{error:?}"))
}

pub fn open_url(url: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("There is no page.")?;
    window.open_with_url_and_target_and_features(url, "_blank", "noopener").map(drop).map_err(|e| text_of(&e))
}

/// Hands the file to the browser, which knows where downloads go.
pub fn save_download(name: &str, content: &[u8]) -> Result<String, String> {
    let save = || {
        let blob = files::blob(content, "application/octet-stream")?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let page = web_sys::window().and_then(|w| w.document()).ok_or(JsValue::NULL)?;
        let link: web_sys::HtmlAnchorElement = page.create_element("a")?.unchecked_into();
        link.set_href(&url);
        link.set_download(name);
        link.click();
        web_sys::Url::revoke_object_url(&url)
    };
    save().map(|()| format!("the downloads: {name}")).map_err(|e| text_of(&e))
}
