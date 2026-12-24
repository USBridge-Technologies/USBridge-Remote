//! Lets an AI assistant on this computer use the machine a session is with.
//!
//! It asks here, without a key of its own; the request goes on to the agent
//! signed with the machine's. What this computer can answer itself, from the
//! picture it shows anyway, does not go on.

use std::{io, net::Ipv4Addr, sync::Arc};

use axum::{Router, body::Bytes, extract::{DefaultBodyLimit, State}, http::{HeaderMap, StatusCode, header}, response::{IntoResponse, Response}, routing::post};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use tokio::{net::TcpListener, runtime::Handle, task::{AbortHandle, spawn_blocking}};
use usbridge_vision::{Picture, Screen, marked};

use crate::api::AgentClient;

pub const PORT: u16 = 8765;
const LARGEST: usize = 4 << 20;

/// What a proxy works with. Asked for every request, since sessions come and
/// go. All but `agent` may take seconds.
pub trait Session: Send + Sync + 'static {
    fn agent(&self) -> Option<AgentClient>;
    /// What the stream shows right now, where there is one.
    fn picture(&self) -> Option<Picture> {
        None
    }
    /// Whether `find` works. It does not have to be asked then.
    fn finds(&self) -> bool {
        false
    }
    fn find(&self, _picture: &Picture, _text: bool) -> Result<Screen, String> {
        Err("this computer has no models".into())
    }
}

/// Runs until it is dropped.
pub struct Proxy {
    pub port: u16,
    work: AbortHandle,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.work.abort();
    }
}

/// What to give the assistant.
pub fn config(port: u16) -> String {
    let config = json!({ "mcpServers": { "usbridge": { "url": format!("http://127.0.0.1:{port}/api/mcp") } } });
    serde_json::to_string_pretty(&config).expect("plain data")
}

/// Listens on this computer only.
pub async fn start(runtime: &Handle, port: u16, session: Arc<dyn Session>) -> io::Result<Proxy> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let port = listener.local_addr()?.port();
    let routes = Router::new().route("/api/mcp", post(answer)).route("/mcp", post(answer)).layer(DefaultBodyLimit::max(LARGEST)).with_state(session);
    let work = runtime.spawn(async move {
        if let Err(error) = axum::serve(listener, routes).await {
            tracing::error!(target: "mcp", %error, "the proxy ended");
        }
    });
    tracing::info!(target: "mcp", port, "the proxy listens");
    Ok(Proxy { port, work: work.abort_handle() })
}

fn refusal(status: StatusCode, id: Value, code: i32, message: impl ToString) -> Response {
    let body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.to_string() } });
    (status, axum::Json(body)).into_response()
}

/// Programs send no `Origin`, browsers always do. A page that points its own
/// name at this computer still has that name in `Host`.
fn from_browser(headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    headers.contains_key(header::ORIGIN) || !matches!(name, "127.0.0.1" | "localhost")
}

/// An answer of a tool.
fn result(id: &Value, picture: &Picture, facts: &Value) -> Vec<u8> {
    let content = json!([
        { "type": "image", "mimeType": "image/png", "data": STANDARD.encode(picture.to_png()) },
        { "type": "text", "text": facts.to_string() },
    ]);
    json!({ "jsonrpc": "2.0", "id": id, "result": { "content": content } }).to_string().into_bytes()
}

/// The machine's own look at its screen.
async fn screenshot(agent: &AgentClient) -> Result<Picture, String> {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "screen.get_image" } });
    let answer = agent.mcp(request.to_string().into_bytes()).await.map_err(|e| e.to_string())?;
    let answer: Value = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
    let content = answer["result"]["content"].as_array().into_iter().flatten();
    let image = content.filter(|c| c["type"] == "image").find_map(|c| c["data"].as_str()).ok_or("the machine gave no picture of its screen")?;
    let png = STANDARD.decode(image).map_err(|e| e.to_string())?;
    Picture::from_png(&png).map_err(|e| e.to_string())
}

/// What this computer can answer itself.
async fn answer_here(session: &Arc<dyn Session>, agent: &AgentClient, request: &Value) -> Option<Result<Vec<u8>, String>> {
    let tool = (request["method"] == "tools/call").then(|| request["params"]["name"].as_str())??;
    let id = request["id"].clone();
    let shown = || {
        let session = session.clone();
        async move { spawn_blocking(move || session.picture()).await.ok().flatten() }
    };
    match tool {
        "screen.get_image" => {
            let picture = shown().await?;
            let facts = json!({ "width": picture.width, "height": picture.height });
            spawn_blocking(move || result(&id, &picture, &facts)).await.ok().map(Ok)
        }
        "ui.parse" if session.finds() => {
            let picture = match shown().await {
                Some(picture) => picture,
                None => match screenshot(agent).await {
                    Ok(picture) => picture,
                    Err(error) => return Some(Err(error)),
                },
            };
            let (session, text) = (session.clone(), request["params"]["arguments"]["text"] == true);
            let found = spawn_blocking(move || {
                let screen = session.find(&picture, text)?;
                Ok(result(&id, &marked(&picture, &screen), &serde_json::to_value(&screen).expect("plain data")))
            });
            Some(found.await.unwrap_or_else(|e| Err(e.to_string())))
        }
        _ => None,
    }
}

/// Agents in software have no `ui.parse` of their own to tell of.
fn with_finder(request: &Value, answer: Vec<u8>) -> Vec<u8> {
    const ABOUT: &str = "Finds the buttons and other elements on the screen of the machine, and its text on request. \
        Returns the picture with everything found marked (red: elements, green: text) and JSON with the bbox of each in pixels, image_width and image_height. \
        Without arguments it takes a fraction of a second and finds elements only. {\"text\": true} also reads the text and names elements by it, which takes longer; use it only to read. \
        To click one, pass the middle of its bbox with image_width and image_height to click_at, double_click_at or move_to of mouse.action. \
        Use it to locate what you have no place for, not after every action.";
    if request["method"] != "tools/list" {
        return answer;
    }
    let Ok(mut list) = serde_json::from_slice::<Value>(&answer) else { return answer };
    match list["result"]["tools"].as_array_mut() {
        Some(tools) if tools.iter().all(|t| t["name"] != "ui.parse") => {
            let text = json!({ "type": "boolean", "description": "Also read the text. Slower." });
            let input = json!({ "type": "object", "properties": { "text": text }, "additionalProperties": false });
            tools.push(json!({ "name": "ui.parse", "description": ABOUT, "inputSchema": input }));
            list.to_string().into_bytes()
        }
        _ => answer,
    }
}

async fn answer(State(session): State<Arc<dyn Session>>, headers: HeaderMap, body: Bytes) -> Response {
    // Any page could use the machine otherwise.
    if from_browser(&headers) {
        return refusal(StatusCode::FORBIDDEN, Value::Null, -32600, "browsers may not use this");
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => return refusal(StatusCode::BAD_REQUEST, Value::Null, -32700, error),
    };
    // A notification: strict assistants take any answer to it for an error.
    let Some(id) = request.get("id").cloned() else { return StatusCode::ACCEPTED.into_response() };
    let Some(agent) = session.agent() else { return refusal(StatusCode::SERVICE_UNAVAILABLE, id, -32000, "no machine is connected in USBridge") };
    let answer = match answer_here(&session, &agent, &request).await {
        Some(answer) => answer,
        None => agent.mcp(body.to_vec()).await.map_err(|e| e.to_string()),
    };
    match answer.map(|a| if session.finds() { with_finder(&request, a) } else { a }) {
        Ok(answer) => ([(header::CONTENT_TYPE, "application/json")], answer).into_response(),
        Err(error) => refusal(StatusCode::BAD_GATEWAY, id, -32000, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Reply, serve};

    struct With(Option<AgentClient>);

    impl Session for With {
        fn agent(&self) -> Option<AgentClient> {
            self.0.clone()
        }
    }

    fn with(agent: Option<AgentClient>) -> Arc<dyn Session> {
        Arc::new(With(agent))
    }

    /// Streams, and finds one thing.
    struct Seeing(AgentClient, bool);

    impl Session for Seeing {
        fn agent(&self) -> Option<AgentClient> {
            Some(self.0.clone())
        }

        fn picture(&self) -> Option<Picture> {
            self.1.then(|| Picture::from_rgba(&[200; 64 * 32 * 4], 64, 32))
        }

        fn finds(&self) -> bool {
            true
        }

        fn find(&self, picture: &Picture, text: bool) -> Result<Screen, String> {
            if text { Err("no letters".into()) } else { Ok(Screen { icons: vec![Default::default()], image_width: picture.width, ..Screen::default() }) }
        }
    }

    #[tokio::test]
    async fn what_the_stream_shows_is_answered_here() {
        crate::init_tls();
        let agent = serve(|request| {
            let request: Value = serde_json::from_slice(&request.body).unwrap();
            let picture = STANDARD.encode(Picture::from_rgba(&[9; 16 * 16 * 4], 16, 16).to_png());
            let result = match request["params"]["name"].as_str() {
                None => json!({ "tools": [{ "name": "mouse.action" }] }),
                Some("screen.get_image") => json!({ "content": [{ "type": "image", "data": picture }] }),
                Some(tool) => json!({ "from": tool }),
            };
            Reply::json(200, json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }))
        })
        .await;
        let client = AgentClient::new(agent.trim_start_matches("http://"), "secret");
        let streaming = start(&Handle::current(), 0, Arc::new(Seeing(client.clone(), true))).await.unwrap();
        let hidden = start(&Handle::current(), 0, Arc::new(Seeing(client, false))).await.unwrap();
        let call = async |proxy: &Proxy, params: Value| -> Value {
            let method = if params.is_null() { "tools/list" } else { "tools/call" };
            let body = json!({ "jsonrpc": "2.0", "id": 3, "method": method, "params": params }).to_string();
            serde_json::from_str(&ask(proxy.port, &body, None).await.1).unwrap()
        };
        let list = call(&streaming, Value::Null).await;
        assert!(list["result"]["tools"][1]["name"] == "ui.parse" && list["id"] == 3, "{list}");
        let facts = |answer: &Value| serde_json::from_str::<Value>(answer["result"]["content"][1]["text"].as_str().unwrap()).unwrap();
        let image = call(&streaming, json!({ "name": "screen.get_image" })).await;
        assert_eq!((&facts(&image)["width"], &image["result"]["content"][0]["mimeType"]), (&json!(64), &json!("image/png")));
        let found = call(&streaming, json!({ "name": "ui.parse" })).await;
        assert!(facts(&found)["ui_elements"].as_array().unwrap().len() == 1 && found["id"] == 3);
        assert_eq!(facts(&call(&hidden, json!({ "name": "ui.parse" })).await)["image_width"], 16, "from the machine's own picture");
        let failed = call(&streaming, json!({ "name": "ui.parse", "arguments": { "text": true } })).await;
        assert_eq!(failed["error"]["message"], "no letters");
        assert_eq!(call(&streaming, json!({ "name": "mouse.action" })).await["result"]["from"], "mouse.action");
    }

    async fn ask(port: u16, body: &str, header: Option<(&str, &str)>) -> (u16, String) {
        let mut request = reqwest::Client::new().post(format!("http://127.0.0.1:{port}/api/mcp")).body(body.to_owned());
        if let Some((name, value)) = header {
            request = request.header(name, value);
        }
        let response = request.send().await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }

    #[tokio::test]
    async fn requests_go_on_signed_and_browsers_are_kept_out() {
        crate::init_tls();
        let agent = serve(|request| {
            assert!(request.path == "/api/mcp" && request.header("x-auth-signature").is_some());
            let id = serde_json::from_slice::<Value>(&request.body).unwrap()["id"].clone();
            if id == 9 { Reply::text(500, "broken") } else { Reply::json(200, json!({ "jsonrpc": "2.0", "id": id, "result": {} })) }
        })
        .await;
        let client = AgentClient::new(agent.trim_start_matches("http://"), "secret");
        let proxy = start(&Handle::current(), 0, with(Some(client))).await.unwrap();
        let list = r#"{"jsonrpc":"2.0","id":7,"method":"tools/list"}"#;
        let (status, body) = ask(proxy.port, list, None).await;
        assert_eq!((status, serde_json::from_str::<Value>(&body).unwrap()["id"].clone()), (200, json!(7)));
        assert_eq!(ask(proxy.port, list, Some(("origin", "https://example.com"))).await.0, 403);
        assert_eq!(ask(proxy.port, list, Some(("host", "example.com:8765"))).await.0, 403);
        assert_eq!(ask(proxy.port, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, None).await, (202, String::new()));
        assert_eq!(ask(proxy.port, "{", None).await.0, 400);
        let (status, body) = ask(proxy.port, r#"{"jsonrpc":"2.0","id":9,"method":"x"}"#, None).await;
        assert!(status == 502 && body.contains("-32000") && body.contains("\"id\":9"), "{body}");
    }

    #[tokio::test]
    async fn it_ends_when_dropped_and_needs_a_machine() {
        crate::init_tls();
        let proxy = start(&Handle::current(), 0, with(None)).await.unwrap();
        let port = proxy.port;
        assert_eq!(ask(port, r#"{"jsonrpc":"2.0","id":1,"method":"x"}"#, None).await.0, 503);
        assert!(start(&Handle::current(), port, with(None)).await.is_err(), "the port is taken");
        drop(proxy);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(start(&Handle::current(), port, with(None)).await.is_ok());
        assert!(config(8765).contains("http://127.0.0.1:8765/api/mcp"));
    }
}
