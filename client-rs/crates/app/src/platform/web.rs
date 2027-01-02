//! What the browser does for a page.

use std::{cell::{Cell, RefCell}, future::{Ready, ready}, io, path::PathBuf};

use usbridge_clipboard::Raw;
pub use usbridge_stream::input::{KeyGrab, MouseCapture};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};

pub use super::{game_layer::*, keys::{on_window_event, window_handle}};
use crate::ui::AppWindow;

pub fn fullscreen_changed(_on: bool) {}

/// Not yet: links with a code are pasted here.
pub const SCANS_QR: bool = false;
pub const SCANS_IN_DIALOG: bool = false;
/// A page cannot ask a KVM for its token.
pub const SETS_UP_OVER_USB: bool = false;

pub fn scan_qr(_show: impl Fn(&super::Picture) -> bool) -> Result<Option<String>, String> {
    Err("Scanning is not available in a browser yet.".into())
}

thread_local! {
    /// The text last seen or put there: browsers only answer later.
    static TEXT: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Goes up with each change of it.
    static CHANGES: Cell<u64> = const { Cell::new(0) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
}

fn note_text(text: String) {
    let new = TEXT.with_borrow(|old| old.as_ref() != Some(&text));
    if new {
        TEXT.set(Some(text));
        CHANGES.set(CHANGES.get() + 1);
    }
}

/// Asks the browser what there is now. It may ask the user, once, and answers
/// only the page in front.
fn ask_for_text() {
    let Some(window) = web_sys::window().filter(|w| w.is_secure_context()) else { return };
    let in_front = window.document().is_some_and(|d| d.has_focus().unwrap_or(false));
    if !in_front || ASKING.replace(true) {
        return;
    }
    let answer = window.navigator().clipboard().read_text();
    spawn_local(async move {
        match JsFuture::from(answer).await {
            Ok(text) => {
                if let Some(text) = text.as_string().filter(|t| !t.is_empty()) {
                    note_text(text);
                }
                ASKING.set(false);
            }
            // The user said no: nobody asks again on this page.
            Err(error) => tracing::info!(target: "clipboard", ?error, "the browser keeps its clipboard"),
        }
    });
}

pub fn copy_text(text: String) -> Result<(), String> {
    let window = web_sys::window().filter(|w| w.is_secure_context()).ok_or("The browser allows it only on a page with https.")?;
    let done = window.navigator().clipboard().write_text(&text);
    spawn_local(async move {
        if let Err(error) = JsFuture::from(done).await {
            tracing::warn!(target: "clipboard", ?error, "the browser did not take it");
        }
    });
    note_text(text);
    Ok(())
}

pub fn read_text() -> Option<String> {
    ask_for_text();
    TEXT.with_borrow(Clone::clone)
}

/// Text only.
struct Clipboard;

impl usbridge_clipboard::Clipboard for Clipboard {
    fn stamp(&mut self) -> io::Result<u64> {
        ask_for_text();
        Ok(CHANGES.get())
    }

    fn read(&mut self) -> io::Result<Option<Raw>> {
        Ok(read_text().map(Raw::Text))
    }

    fn write(&mut self, what: &Raw) -> io::Result<()> {
        match what {
            Raw::Text(text) => copy_text(text.clone()).map_err(io::Error::other),
            Raw::Image(_) | Raw::Files(_) => Err(io::Error::new(io::ErrorKind::Unsupported, "the clipboard of a browser takes text only")),
        }
    }
}

pub fn clipboard() -> Box<dyn usbridge_clipboard::Clipboard> {
    Box::new(Clipboard)
}

/// A page cannot read a file later on.
pub const PICKS_FILES: bool = false;

pub fn pick_files(_: &AppWindow, _: &str, _: &[&str]) -> Ready<Vec<PathBuf>> {
    ready(Vec::new())
}

fn text_of(error: &JsValue) -> String {
    format!("{error:?}")
}

pub fn open_url(url: &str) -> Result<(), String> {
    let window = web_sys::window().ok_or("There is no page.")?;
    window.open_with_url_and_target_and_features(url, "_blank", "noopener").map(drop).map_err(|e| text_of(&e))
}

/// Hands the file to the browser, which knows where downloads go.
pub fn save_download(name: &str, content: &[u8]) -> Result<String, String> {
    let save = || {
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(content));
        let blob = web_sys::Blob::new_with_u8_array_sequence(&parts)?;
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
