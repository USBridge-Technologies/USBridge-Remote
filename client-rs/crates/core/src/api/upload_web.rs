//! Copies an image to the card of a KVM from a page. `fetch` does not say how
//! much has gone out, so this is an XMLHttpRequest.

use std::{cell::Cell, rc::Rc, sync::{Arc, atomic::{AtomicU64, Ordering}}};

use futures_util::future::poll_fn;
use js_sys::{Array, Promise, Uint8Array};
use reqwest::{Method, StatusCode};
use sha2::{Digest, Sha256};
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, File, ProgressEvent, XmlHttpRequest};

use super::{AgentClient, ApiError, form::{Form, PIECE, UPLOAD_TIMEOUT, unreadable}};
use crate::http::Answer;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = setTimeout)]
    fn soon(call: &js_sys::Function, ms: i32);
}

/// Of a file, which the browser reads only as it is asked for. Larger than
/// over there, as each asks the browser anew.
const AT_ONCE: f64 = (16 * PIECE) as f64;

fn text_of(error: &JsValue) -> String {
    js_sys::Reflect::get(error, &"message".into()).ok().and_then(|m| m.as_string()).unwrap_or_else(|| "unknown error".into())
}

fn broken(error: JsValue) -> ApiError {
    ApiError::Unreachable(text_of(&error))
}

/// Given up when it is dropped.
struct Going(XmlHttpRequest);

impl Drop for Going {
    fn drop(&mut self) {
        let _ = self.0.abort();
    }
}

impl AgentClient {
    /// Copies an image to the KVM's card. `sent` counts what has gone out.
    /// It is read twice: its hash is signed, so that nobody on the way can put
    /// another image in its place.
    pub fn upload_image(&self, name: &str, file: File, sent: Arc<AtomicU64>) -> impl Future<Output = Result<(), ApiError>> + Send + use<> {
        let (this, name) = (self.clone(), name.to_owned());
        usbridge_rt::local(async move { this.upload(&name, &file, sent).await })
    }

    async fn upload(&self, name: &str, file: &File, sent: Arc<AtomicU64>) -> Result<(), ApiError> {
        if self.is_distant() {
            return Err(ApiError::Refused { status: 0, message: "Images can only be copied to a machine that this browser reaches itself.".into() });
        }
        let Form { boundary, head, tail } = Form::of(name);
        let mut hash = Sha256::new_with_prefix(&head);
        let (mut at, all) = (0.0, file.size());
        while at < all {
            let piece = file.slice_with_f64_and_f64(at, (at + AT_ONCE).min(all)).map_err(|e| unreadable(text_of(&e)))?;
            let bytes = JsFuture::from(piece.array_buffer()).await.map_err(|e| unreadable(text_of(&e)))?;
            hash.update(Uint8Array::new(&bytes).to_vec());
            at += AT_ONCE;
            // The page shows and answers something meanwhile.
            let _ = JsFuture::from(Promise::new(&mut |done, _| soon(&done, 0))).await;
        }
        let uri = Form::uri(hash.chain_update(&tail));
        let whole = Blob::new_with_blob_sequence(&Array::of3(&head.into(), file, &tail.into())).map_err(|e| unreadable(text_of(&e)))?;

        let request = XmlHttpRequest::new().map_err(broken)?;
        request.open("POST", &format!("{}{uri}", self.0.base)).map_err(broken)?;
        request.set_timeout(UPLOAD_TIMEOUT.as_millis() as u32);
        let mut headers = self.signature(&Method::POST, &uri, b"");
        headers.extend([("X-File-Size", all.to_string()), ("Content-Type", format!("multipart/form-data; boundary={boundary}"))]);
        for (name, value) in headers {
            request.set_request_header(name, &value).map_err(broken)?;
        }
        let progress = Closure::<dyn FnMut(ProgressEvent)>::new(move |event: ProgressEvent| sent.store(event.loaded().min(all) as u64, Ordering::Relaxed));
        request.upload().map_err(broken)?.set_onprogress(Some(progress.as_ref().unchecked_ref()));
        let (over, waker) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(None::<std::task::Waker>)));
        let ended = Closure::<dyn FnMut()>::new({
            let (over, waker) = (over.clone(), waker.clone());
            move || {
                over.set(true);
                waker.take().inspect(std::task::Waker::wake_by_ref);
            }
        });
        request.set_onloadend(Some(ended.as_ref().unchecked_ref()));
        let going = Going(request);
        going.0.send_with_opt_blob(Some(&whole)).map_err(broken)?;
        poll_fn(|context| {
            waker.set(Some(context.waker().clone()));
            if over.get() { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
        })
        .await;
        let status = going.0.status().map_err(broken)?;
        // Nothing came: the network, or a server that says no to other pages.
        let status = StatusCode::from_u16(status).map_err(|_| ApiError::Unreachable("the connection was lost".into()))?;
        let body = going.0.response_text().ok().flatten().unwrap_or_default().into_bytes();
        going.0.set_onloadend(None);
        Self::understood::<serde_json::Value>(Answer { status, body }).map(drop)
    }
}
