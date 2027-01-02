//! The clipboard of a browser: text and pictures. It gives no files to pages.

use std::{cell::{Cell, RefCell}, io};

use js_sys::{Array, Object, Promise, Reflect};
use usbridge_clipboard::Raw;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, ClipboardItem, Window};

use super::files;

const PNG: &str = "image/png";
/// A picture is read anew each time, and that is work.
const PICTURES_EACH_MS: f64 = 3000.0;

thread_local! {
    /// What was last seen or put there: browsers only answer later.
    static SEEN: RefCell<Option<Raw>> = const { RefCell::new(None) };
    /// Goes up with each change of it.
    static CHANGES: Cell<u64> = const { Cell::new(0) };
    static ASKING: Cell<bool> = const { Cell::new(false) };
    static ASKED_AT: Cell<f64> = const { Cell::new(0.0) };
    /// A picture was just put there: the browser gives back another file of it.
    static OURS: Cell<bool> = const { Cell::new(false) };
}

fn note(now: Raw) {
    if SEEN.with_borrow(|old| old.as_ref() == Some(&now)) {
        return;
    }
    let ours = OURS.take() && matches!(now, Raw::Image(_));
    SEEN.set(Some(now));
    if !ours {
        CHANGES.set(CHANGES.get() + 1);
    }
}

fn page() -> Result<Window, &'static str> {
    web_sys::window().filter(Window::is_secure_context).ok_or("The browser allows it only on a page with https.")
}

fn has(window: &Window, method: &str) -> bool {
    Reflect::get(&window.navigator().clipboard(), &method.into()).is_ok_and(|m| m.is_function())
}

async fn look(window: Window) -> Result<Option<Raw>, JsValue> {
    let clipboard = window.navigator().clipboard();
    if !has(&window, "read") {
        let text = JsFuture::from(clipboard.read_text()).await?;
        return Ok(text.as_string().filter(|t| !t.is_empty()).map(Raw::Text));
    }
    let items: Array = JsFuture::from(clipboard.read()).await?.unchecked_into();
    // Text first: programs put a picture of it beside it.
    for kind in ["text/plain", PNG] {
        for item in items.iter().map(JsCast::unchecked_into::<ClipboardItem>) {
            if !item.types().includes(&kind.into(), 0) {
                continue;
            }
            let blob: Blob = JsFuture::from(item.get_type(kind)).await?.unchecked_into();
            let content = files::bytes(&blob).await.map_err(JsValue::from)?;
            if !content.is_empty() {
                return Ok(Some(if kind == PNG { Raw::Image(content) } else { Raw::Text(String::from_utf8_lossy(&content).into_owned()) }));
            }
        }
    }
    Ok(None)
}

/// Asks the browser what there is now. It may ask the user, once, and answers
/// only the page in front.
fn ask() {
    let Ok(window) = page() else { return };
    let in_front = window.document().is_some_and(|d| d.has_focus().unwrap_or(false));
    let now = js_sys::Date::now();
    let early = SEEN.with_borrow(|s| matches!(s, Some(Raw::Image(_)))) && now - ASKED_AT.get() < PICTURES_EACH_MS;
    if !in_front || early || ASKING.replace(true) {
        return;
    }
    ASKED_AT.set(now);
    let changes = CHANGES.get();
    spawn_local(async move {
        match look(window).await {
            Ok(found) => {
                // Not if something was put there in the meantime.
                if let Some(found) = found.filter(|_| CHANGES.get() == changes) {
                    note(found);
                }
                ASKING.set(false);
            }
            // The user has gone to another page while it was read.
            Err(_) if !web_sys::window().and_then(|w| w.document()).is_some_and(|d| d.has_focus().unwrap_or(false)) => ASKING.set(false),
            // The user said no: nobody asks again on this page.
            Err(error) => tracing::info!(target: "clipboard", ?error, "the browser keeps its clipboard"),
        }
    });
}

fn finish(done: Promise) {
    spawn_local(async move {
        if let Err(error) = JsFuture::from(done).await {
            OURS.set(false);
            tracing::warn!(target: "clipboard", ?error, "the browser did not take it");
        }
    });
}

pub fn copy_text(text: String) -> Result<(), String> {
    finish(page()?.navigator().clipboard().write_text(&text));
    note(Raw::Text(text));
    Ok(())
}

fn copy_picture(png: &[u8]) -> Result<(), String> {
    let window = page()?;
    if !has(&window, "write") {
        return Err("This browser takes no pictures from a page.".into());
    }
    let item = || {
        let parts = Object::new();
        Reflect::set(&parts, &PNG.into(), &files::blob(png, PNG)?.into())?;
        ClipboardItem::new_with_record_from_str_to_blob_promise(&parts)
    };
    let item = item().map_err(|e| super::text_of(&e))?;
    finish(window.navigator().clipboard().write(&Array::of1(&item)));
    note(Raw::Image(png.to_vec()));
    OURS.set(true);
    Ok(())
}

pub fn read_text() -> Option<String> {
    ask();
    SEEN.with_borrow(|seen| match seen {
        Some(Raw::Text(text)) => Some(text.clone()),
        _ => None,
    })
}

struct Clipboard;

impl usbridge_clipboard::Clipboard for Clipboard {
    fn stamp(&mut self) -> io::Result<u64> {
        ask();
        Ok(CHANGES.get())
    }

    fn read(&mut self) -> io::Result<Option<Raw>> {
        ask();
        Ok(SEEN.with_borrow(Clone::clone))
    }

    fn write(&mut self, what: &Raw) -> io::Result<()> {
        match what {
            Raw::Text(text) => copy_text(text.clone()).map_err(io::Error::other),
            Raw::Image(png) => copy_picture(png).map_err(io::Error::other),
            Raw::Files(_) => Err(io::Error::new(io::ErrorKind::Unsupported, "the clipboard of a browser takes no files")),
        }
    }
}

pub fn clipboard() -> Box<dyn usbridge_clipboard::Clipboard> {
    Box::new(Clipboard)
}
