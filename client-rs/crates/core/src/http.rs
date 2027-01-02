//! Requests, the same from every system. In a browser the page's own `fetch`
//! makes them: it decides itself about connections, proxies and certificates.

use std::time::Duration;

use reqwest::{Client, ClientBuilder, Error, RequestBuilder, StatusCode};

use crate::connection::DEFAULT_PORT;

pub(crate) struct Answer {
    pub status: StatusCode,
    pub body: Vec<u8>,
}

/// For machines of the user: never through a proxy. Each request says itself
/// how long it may take.
pub(crate) fn near(connect: Duration) -> ClientBuilder {
    #[cfg(not(target_arch = "wasm32"))]
    return Client::builder().connect_timeout(connect).no_proxy();
    #[cfg(target_arch = "wasm32")]
    {
        let _ = connect;
        Client::builder()
    }
}

/// The address of an agent.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn base(name: &str, port: Option<u16>) -> String {
    format!("http://{name}:{}", port.unwrap_or(DEFAULT_PORT))
}

/// The address of an agent. A page that came with https may only ask others
/// with https, and a machine that serves the page itself is where it came from.
#[cfg(target_arch = "wasm32")]
pub(crate) fn base(name: &str, port: Option<u16>) -> String {
    const SAFE_PORT: u16 = 8443;
    let page = web_sys::window().map(|w| w.location());
    let part = |get: fn(&web_sys::Location) -> Result<String, wasm_bindgen::JsValue>| page.as_ref().and_then(|l| get(l).ok()).unwrap_or_default();
    if part(web_sys::Location::hostname).eq_ignore_ascii_case(name) && part(web_sys::Location::pathname).len() <= 1 && port.is_none_or(|p| p == DEFAULT_PORT) {
        return part(web_sys::Location::origin);
    }
    if part(web_sys::Location::protocol) == "https:" {
        return format!("https://{name}:{}", port.filter(|p| *p != DEFAULT_PORT).unwrap_or(SAFE_PORT));
    }
    format!("http://{name}:{}", port.unwrap_or(DEFAULT_PORT))
}

/// For servers on the internet, which are told who asks.
pub(crate) fn far() -> Client {
    #[cfg(not(target_arch = "wasm32"))]
    let builder = Client::builder().user_agent("usbridge-client");
    #[cfg(target_arch = "wasm32")]
    let builder = Client::builder();
    builder.build().expect("TLS provider is installed")
}

pub(crate) fn fetch(request: RequestBuilder) -> impl Future<Output = Result<Answer, Error>> + Send {
    usbridge_rt::local(async move {
        let answer = request.send().await?;
        let status = answer.status();
        Ok(Answer { status, body: answer.bytes().await?.into() })
    })
}
