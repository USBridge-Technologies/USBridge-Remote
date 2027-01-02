//! Files that the user chooses for the page. It may read them until it is
//! closed, and never learns where they are.

use js_sys::{Array, Function, Promise};
use send_wrapper::SendWrapper;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::JsFuture;
use web_sys::{File, HtmlInputElement};

/// Opens the browser's window for it. Empty when the user closes that. Only
/// right after a click: browsers open it for nothing else.
pub fn pick(accept: &str, several: bool) -> impl Future<Output = Vec<File>> + Send + use<> {
    let asked = ask(accept, several);
    usbridge_rt::local(async move {
        let Ok((input, closed)) = asked else { return Vec::new() };
        let _ = JsFuture::from(closed).await;
        let files = input.files();
        input.remove();
        files.map(|files| (0..files.length()).filter_map(|i| files.get(i)).collect()).unwrap_or_default()
    })
}

fn ask(accept: &str, several: bool) -> Result<(SendWrapper<HtmlInputElement>, Promise), JsValue> {
    let page = web_sys::window().and_then(|w| w.document()).ok_or(JsValue::NULL)?;
    let input: HtmlInputElement = page.create_element("input")?.unchecked_into();
    input.set_type("file");
    input.set_accept(accept);
    input.set_multiple(several);
    input.set_hidden(true);
    // Some browsers forget the answer of one that is not on the page.
    page.body().ok_or(JsValue::NULL)?.append_child(&input)?;
    let closed = Promise::new(&mut |done: Function, _| {
        let call = Closure::once_into_js(move || done.call0(&JsValue::NULL));
        for name in ["change", "cancel"] {
            let _ = input.add_event_listener_with_callback(name, call.unchecked_ref());
        }
    });
    input.click();
    Ok((SendWrapper::new(input), closed))
}

/// The bytes of a file or of what the clipboard has.
pub async fn bytes(of: &web_sys::Blob) -> Result<Vec<u8>, String> {
    let all = JsFuture::from(of.array_buffer()).await.map_err(|e| super::text_of(&e))?;
    Ok(js_sys::Uint8Array::new(&all).to_vec())
}

pub fn blob(content: &[u8], kind: &str) -> Result<web_sys::Blob, JsValue> {
    let options = web_sys::BlobPropertyBag::new();
    options.set_type(kind);
    web_sys::Blob::new_with_u8_array_sequence_and_options(&Array::of1(&js_sys::Uint8Array::from(content)), &options)
}
