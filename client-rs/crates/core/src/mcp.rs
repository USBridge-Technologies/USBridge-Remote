//! Lets an AI assistant on this computer use the machine a session is with.
//!
//! It asks here, without a key of its own; the request goes on to the agent
//! signed with the machine's. What this computer can answer itself, from the
//! picture it shows anyway, does not go on.

mod desk;
mod keys;
mod modern;
mod path;
mod skill;
mod view;

use std::{io, net::Ipv4Addr, sync::Arc};

use axum::{Router, body::Bytes, extract::{DefaultBodyLimit, State}, http::{HeaderMap, StatusCode, header}, response::{IntoResponse, Response}, routing::post};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use tokio::{net::TcpListener, runtime::Handle, sync::Mutex, task::{AbortHandle, spawn_blocking}};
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
    /// Goes to a place, in parts of the picture from 0 to 1, and presses or
    /// lets go of a button there: 1 left, 2 right, 3 middle. Returns whether
    /// there is a stream to send it with; the agent is asked otherwise.
    fn mouse(&self, _place: (f64, f64), _button: Option<(u8, bool)>) -> bool {
        false
    }
    /// The same for keys to hold, added up: 1 Ctrl, 2 Shift, 4 Alt, 8 Super.
    fn hold(&self, _keys: u8, _down: bool) -> bool {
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

/// The session, and what its assistant knows of the screen.
struct Proxied {
    session: Arc<dyn Session>,
    /// One at a time: there is one mouse.
    desk: Mutex<desk::Desk>,
}

/// What to give the assistant.
pub fn config(port: u16) -> String {
    let config = json!({ "mcpServers": { "usbridge": { "type": "http", "url": format!("http://127.0.0.1:{port}/api/mcp") } } });
    serde_json::to_string_pretty(&config).expect("plain data")
}

/// Listens on this computer only.
pub async fn start(runtime: &Handle, port: u16, session: Arc<dyn Session>) -> io::Result<Proxy> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let port = listener.local_addr()?.port();
    let routes = Router::new().route("/api/mcp", post(answer)).route("/mcp", post(answer)).layer(DefaultBodyLimit::max(LARGEST)).with_state(Arc::new(Proxied { session, desk: Mutex::default() }));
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

/// An answer in words. What went wrong is one too: the assistant reads why.
fn said(id: &Value, text: Result<String, String>) -> Vec<u8> {
    let failed = text.is_err();
    let content = json!([{ "type": "text", "text": text.unwrap_or_else(|e| e) }]);
    json!({ "jsonrpc": "2.0", "id": id, "result": { "content": content, "isError": failed } }).to_string().into_bytes()
}

/// What this computer can answer itself.
async fn answer_here(proxied: &Proxied, agent: &AgentClient, request: &Value) -> Option<Result<Vec<u8>, String>> {
    let session = &proxied.session;
    let tool = (request["method"] == "tools/call").then(|| request["params"]["name"].as_str())??;
    let id = request["id"].clone();
    let shown = || {
        let session = session.clone();
        async move { spawn_blocking(move || session.picture()).await.ok().flatten() }
    };
    let arguments = request["params"]["arguments"].clone();
    match tool {
        "screen.get_image" => {
            let picture = match shown().await {
                Some(picture) => picture,
                None => match screenshot(agent).await {
                    Ok(picture) => picture,
                    // It says best itself what is wrong.
                    Err(_) => return None,
                },
            };
            let small = move || match desk::picture(&picture, arguments) {
                Ok((picture, facts)) => result(&id, &picture, &facts),
                Err(why) => said(&id, Err(why)),
            };
            spawn_blocking(small).await.ok().map(Ok)
        }
        "screen.read" if session.finds() => Some(Ok(said(&id, desk::read(&mut *proxied.desk.lock().await, session, agent, arguments).await))),
        "ui.do" if session.finds() => {
            let done = desk::act(&mut *proxied.desk.lock().await, session, agent, arguments).await;
            Some(Ok(match done {
                Ok(done) => {
                    let mut content = vec![json!({ "type": "text", "text": done.text })];
                    if let Some((picture, facts)) = done.picture {
                        let png = spawn_blocking(move || STANDARD.encode(picture.to_png())).await.unwrap_or_default();
                        content.push(json!({ "type": "image", "mimeType": "image/png", "data": png }));
                        content.push(json!({ "type": "text", "text": facts.to_string() }));
                    }
                    json!({ "jsonrpc": "2.0", "id": id, "result": { "content": content, "isError": done.failed } }).to_string().into_bytes()
                }
                Err(why) => said(&id, Err(why)),
            }))
        }
        skill::GUIDE if session.finds() => Some(Ok(said(&id, skill::guide(&arguments)))),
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

/// Said once, when an assistant connects.
const HOW: &str = "This is the screen, keyboard and mouse of another computer. \
    Call screen.read once to know the screen, then ui.do with as many steps as you are sure of: it waits for the screen by itself and answers with what is new on it, so there is no need to look again. \
    Icons and text are found by models, which can misread or miss something: a step that fails comes with a small picture, and screen.get_image with area shows a detail; click a place [x,y] then. Take pictures only for that and for what words do not tell. Places are the same in all of them, and may have decimals: the real screen can be finer. \
    Programs for drawing take strokes with draw, and exact measures best by their own fields and command lines. \
    More on all this is in the skill computer, and the tool ui.guide tells the same.";

/// What is offered instead of single keys, clicks and pictures.
fn tools() -> Value {
    let target = json!({ "description": "text on the screen, a number from screen.read, or [x,y]" });
    let with = |more: &str| json!({ "description": format!("{more}; {}", target["description"].as_str().unwrap_or_default()) });
    let area = json!({ "type": "array", "items": { "type": "number" }, "description": "[left,top,right,bottom]" });
    json!([
        {
            "name": "screen.read",
            "description": "The screen in words, a line to each row: y<height>: [number]text@<x>. A number without text is an icon. Far cheaper than a picture.",
            "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
                "find": { "type": "string", "description": "only what says this" },
                "area": area,
            } },
        },
        {
            "name": "ui.do",
            "description": "Does steps in order and stops at one that fails. Waits for what it is to click and until the screen is done, then tells what is new on it. \
                Example: [{\"key\":\"ctrl+l\"},{\"type\":\"example.com\",\"enter\":true},{\"click\":\"Sign in\"},{\"wait\":\"Welcome\"}]",
            "inputSchema": { "type": "object", "required": ["steps"], "additionalProperties": false, "properties": { "show": { "type": "boolean", "description": "also a picture of the part that changed, to check a drawing" }, "steps": { "type": "array", "items": {
                "type": "object", "additionalProperties": false, "description": "one of click, move, type, key, scroll, drag, draw, wait",
                "properties": {
                    "click": target,
                    "double": { "type": "boolean" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "move": with("hover"),
                    "type": { "type": "string" },
                    "into": with("what to click before typing"),
                    "enter": { "type": "boolean", "description": "press it after typing" },
                    "key": { "type": "string", "description": "enter, esc, ctrl+shift+t, super; several with spaces between" },
                    "scroll": { "type": "integer", "description": "notches, down is positive" },
                    "at": with("where to scroll"),
                    "drag": { "type": "array", "description": "[from, to]" },
                    "draw": { "type": "string", "description": "an SVG path in places of the screen, such as M100 100C150 50 250 50 300 100; the button is down along each stroke" },
                    "hold": { "type": "string", "description": "keys held meanwhile, such as shift or ctrl+alt" },
                    "wait": { "description": "text to appear, or seconds" },
                    "gone": { "type": "boolean", "description": "wait for the text to go" },
                    "seconds": { "type": "number", "description": "how long to wait at most" },
                    "nth": { "type": "integer", "description": "which, if the text is there more than once" },
                },
            } } } },
        },
        {
            "name": "screen.get_image",
            "description": "A picture of the screen, or of an area in detail.",
            "inputSchema": { "type": "object", "additionalProperties": false, "properties": { "area": area, "width": { "type": "integer", "description": "at most, 1280 if not given" } } },
        },
        skill::tool(),
    ])
}

/// Offers the tools of this computer. Those they make needless still work, but
/// reading of them costs.
fn with_ours(request: &Value, answer: Vec<u8>) -> Vec<u8> {
    const NEEDLESS: [&str; 7] = ["screen.get_image", "keyboard.send", "mouse.action", "ui.parse", "screen.read", "ui.do", skill::GUIDE];
    let method = request["method"].as_str().unwrap_or_default();
    if !matches!(method, "tools/list" | "initialize") {
        return answer;
    }
    let Ok(mut all) = serde_json::from_slice::<Value>(&answer) else { return answer };
    if method == "initialize" {
        if !all["result"].is_object() {
            return answer;
        }
        all["result"]["instructions"] = HOW.into();
    } else {
        let Some(theirs) = all["result"]["tools"].as_array_mut() else { return answer };
        theirs.retain(|t| !NEEDLESS.iter().any(|name| t["name"] == *name));
        let Value::Array(ours) = tools() else { return answer };
        theirs.splice(0..0, ours);
    }
    all.to_string().into_bytes()
}

async fn answer(State(proxied): State<Arc<Proxied>>, headers: HeaderMap, body: Bytes) -> Response {
    let session = &proxied.session;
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
    let refused = |modern::Refusal(status, error)| (status, axum::Json(json!({ "jsonrpc": "2.0", "id": id, "error": error }))).into_response();
    let is_modern = match modern::check(&headers, &request) {
        Ok(is_modern) => is_modern,
        Err(why) => return refused(why),
    };
    let method = request["method"].as_str().unwrap_or_default();
    let in_words = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string().into_bytes();
    let ready = |answer: Vec<u8>| {
        let (status, answer) = if is_modern { modern::completed(method, answer) } else { (StatusCode::OK, answer) };
        (status, [(header::CONTENT_TYPE, "application/json")], answer).into_response()
    };
    if is_modern && let Some(answer) = modern::answer(&request, session.finds(), HOW) {
        return answer.map_or_else(refused, |result| ready(in_words(result)));
    }
    if method == "resources/read" && session.finds() && let Some(file) = skill::file(&request["params"]["uri"]) {
        return ready(in_words(file));
    }
    let Some(agent) = session.agent() else { return refusal(StatusCode::SERVICE_UNAVAILABLE, id, -32000, "no machine is connected in USBridge") };
    let answer = match answer_here(&proxied, &agent, &request).await {
        Some(answer) => answer,
        None => agent.mcp(body.to_vec()).await.map_err(|e| e.to_string()),
    };
    match answer.map(|a| if session.finds() { with_ours(&request, a) } else { a }) {
        Ok(answer) => ready(answer),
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
        let names: Vec<_> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names == ["screen.read", "ui.do", "screen.get_image", "ui.guide"] && list["id"] == 3, "in place of the machine's own");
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

    /// A dialog that opens where "Open" is clicked, and what was done to it.
    #[derive(Default)]
    struct Desktop {
        agent: Option<AgentClient>,
        done: std::sync::Mutex<Vec<String>>,
        is_open: std::sync::atomic::AtomicBool,
    }

    impl Session for Desktop {
        fn agent(&self) -> Option<AgentClient> {
            self.agent.clone()
        }

        fn picture(&self) -> Option<Picture> {
            let open = self.is_open.load(std::sync::atomic::Ordering::Relaxed);
            // Twice as fine as the places an assistant is told.
            let mut picture = Picture { width: 2560, height: 1440, pixels: vec![40; 2560 * 1440 * 3] };
            if open {
                picture.pixels[2560 * 3 * 800..2560 * 3 * 1000].fill(200);
            }
            Some(picture)
        }

        fn finds(&self) -> bool {
            true
        }

        fn mouse(&self, (x, y): (f64, f64), button: Option<(u8, bool)>) -> bool {
            self.done.lock().unwrap().push(format!("{:.0},{:.0} {button:?}", x * 1280.0, y * 720.0));
            if button == Some((1, false)) && y < 0.5 {
                self.is_open.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            true
        }

        fn hold(&self, keys: u8, down: bool) -> bool {
            self.done.lock().unwrap().push(format!("hold {keys} {down}"));
            true
        }

        fn find(&self, picture: &Picture, _text: bool) -> Result<Screen, String> {
            let line = |text: &str, x1: f64, y1: f64| usbridge_vision::Text { text: text.into(), confidence: 1.0, bbox: usbridge_vision::Area { x1, y1, x2: x1 + 200.0, y2: y1 + 40.0 }, ..Default::default() };
            let mut text = vec![line("Open", 100.0, 100.0), line("Twice", 100.0, 200.0), line("Twice", 800.0, 200.0)];
            if picture.pixels[2560 * 3 * 900] == 200 {
                text.push(line("Welcome", 100.0, 880.0));
            }
            Ok(Screen { text, ..Screen::default() })
        }
    }

    #[tokio::test]
    async fn steps_are_done_and_only_what_is_new_is_told() {
        let agent = serve(|request| {
            let request: Value = serde_json::from_slice(&request.body).unwrap();
            let refused = request["params"]["arguments"]["key_code"] == 58;
            Reply::json(200, json!({ "jsonrpc": "2.0", "id": 1, "result": { "content": [{ "type": "text", "text": "no such key" }], "isError": refused } }))
        })
        .await;
        crate::init_tls();
        let desktop = Arc::new(Desktop { agent: Some(AgentClient::new(agent.trim_start_matches("http://"), "secret")), ..Desktop::default() });
        let proxy = start(&Handle::current(), 0, desktop.clone()).await.unwrap();
        let call = async |tool: &str, arguments: Value| {
            let body = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": tool, "arguments": arguments } }).to_string();
            let answer: Value = serde_json::from_str(&ask(proxy.port, &body, None).await.1).unwrap();
            (answer["result"]["content"][0]["text"].as_str().unwrap_or_default().to_owned(), answer["result"]["isError"] == true)
        };
        let done = || std::mem::take(&mut *desktop.done.lock().unwrap());

        assert_eq!(call("screen.read", json!({})).await.0, "y60: [1]Open@100\ny110: [2]Twice@100 [3]Twice@450\n");
        let (told, failed) = call("ui.do", json!({ "steps": [{ "click": "open", "hold": "ctrl" }, { "wait": "welcome" }] })).await;
        assert!(told.starts_with("1. clicked [1]\"Open\" at 100,60\n2. [4]\"Welcome\"") && told.ends_with("new are:\ny450: [4]Welcome@100\n") && !failed, "{told}");
        assert_eq!(done(), ["hold 1 true", "100,60 None", "100,60 Some((1, true))", "100,60 Some((1, false))", "hold 1 false"]);

        let (told, failed) = call("ui.do", json!({ "steps": [{ "click": "twice" }, { "key": "enter" }] })).await;
        assert!(failed && told.contains("2 times") && told.contains("[3]") && told.contains("not done") && done().is_empty(), "{told}");
        let (told, failed) = call("ui.do", json!({ "steps": [{ "draw": "M200 400L205 400", "hold": "shift" }, { "click": 3 }] })).await;
        assert!(!failed && told.contains("drew 1") && told.contains("clicked [3]"), "{told}");
        assert_eq!(done()[..7], ["hold 2 true", "200,400 None", "200,400 Some((1, true))", "202,400 None", "205,400 None", "205,400 Some((1, false))", "hold 2 false"]);
        // Nothing is done of what cannot be understood, and keys come up.
        for (steps, why) in [(json!([{ "click": 3 }, { "klick": 3 }]), "klick"), (json!([{ "click": 3 }, { "enter": true }]), "step 2"), (json!([{ "click": [2000, 5] }]), "1280 by 720"), (json!([{ "key": "f1" }]), "no such key")] {
            let (told, failed) = call("ui.do", json!({ "steps": steps })).await;
            assert!(failed && told.contains(why) && done().is_empty(), "{told}");
        }
        let body = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "ui.do", "arguments": { "show": true, "steps": [{ "wait": 0 }] } } }).to_string();
        let answer: Value = serde_json::from_str(&ask(proxy.port, &body, None).await.1).unwrap();
        assert_eq!(answer["result"]["content"].as_array().unwrap().len(), 1, "no picture of what did not change");
        // What was typed may be seen again, which is not what is meant.
        let (told, failed) = call("ui.do", json!({ "steps": [{ "type": "?q=twi" }, { "wait": "twi", "seconds": 0.3 }, { "type": "twice" }, { "wait": "twice", "seconds": 0.3 }] })).await;
        assert!(!failed && told.contains("after 0.3 s") && told.contains("after 0.0 s"), "{told}");
        call("ui.do", json!({ "steps": [{ "key": "super" }] })).await;
        assert_eq!(done(), ["hold 8 true", "hold 8 false"]);

        let (facts, _) = call("screen.get_image", json!({ "area": [100, 50, 300, 150] })).await;
        assert!(facts.is_empty(), "the picture is first");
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
    async fn new_assistants_get_the_skill_and_old_ones_the_guide() {
        crate::init_tls();
        // Knows nothing of the new protocol.
        let agent = serve(|request| {
            let request: Value = serde_json::from_slice(&request.body).unwrap();
            let id = &request["id"];
            match request["method"].as_str().unwrap() {
                "tools/list" => Reply::json(200, json!({ "jsonrpc": "2.0", "id": id, "result": { "tools": [] } })),
                _ => Reply::json(404, json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not found" } })),
            }
        })
        .await;
        let client = AgentClient::new(agent.trim_start_matches("http://"), "secret");
        let proxy = start(&Handle::current(), 0, Arc::new(Seeing(client.clone(), true))).await.unwrap();
        let blind = start(&Handle::current(), 0, with(Some(client))).await.unwrap();
        let call = async |proxy: &Proxy, version: &str, method: &str, mut params: Value, name: Option<&str>| -> (u16, Value) {
            params["_meta"] = json!({ "io.modelcontextprotocol/protocolVersion": version, "io.modelcontextprotocol/clientCapabilities": {} });
            let body = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params }).to_string();
            let mut request = reqwest::Client::new().post(format!("http://127.0.0.1:{}/api/mcp", proxy.port)).header("MCP-Protocol-Version", version).header("Mcp-Method", method).body(body);
            if let Some(name) = name {
                request = request.header("Mcp-Name", name);
            }
            let response = request.send().await.unwrap();
            (response.status().as_u16(), serde_json::from_str(&response.text().await.unwrap()).unwrap())
        };
        const NOW: &str = "2026-07-28";
        let (status, found) = call(&proxy, NOW, "server/discover", json!({}), None).await;
        let found = &found["result"];
        assert!(status == 200 && found["supportedVersions"] == json!([NOW]) && found["capabilities"]["extensions"][skill::EXTENSION].is_object() && found["instructions"].is_string());
        for method in ["skills/list", "tools/list", "server/discover"] {
            let (_, answer) = call(&proxy, NOW, method, json!({}), None).await;
            let result = &answer["result"];
            assert!(result["resultType"] == "complete" && result["ttlMs"].is_u64() && result["cacheScope"] == "private" && answer["id"] == 7, "{answer}");
        }
        let (_, skills) = call(&proxy, NOW, "skills/list", json!({}), None).await;
        let listed = &skills["result"]["skills"][0];
        let uri = listed["uri"].as_str().unwrap();
        assert_eq!(&call(&proxy, NOW, "skills/get", json!({ "uri": uri }), None).await.1["result"]["skill"], listed);
        let (_, read) = call(&proxy, NOW, "resources/read", json!({ "uri": uri }), Some(uri)).await;
        assert!(read["result"]["contents"][0]["text"].as_str().unwrap().starts_with("---\nname: computer") && read["result"]["resultType"] == "complete");

        let code = |(status, answer): (u16, Value)| (status, answer["error"]["code"].as_i64().unwrap_or_default());
        assert_eq!(code(call(&proxy, NOW, "skills/get", json!({ "uri": "skill://other/SKILL.md" }), None).await), (400, -32602));
        assert_eq!(code(call(&proxy, "2027-01-01", "tools/list", json!({}), None).await), (400, -32022));
        assert_eq!(code(call(&proxy, NOW, "resources/read", json!({ "uri": uri }), Some("skill://other")).await), (400, -32020));
        assert_eq!(code(call(&proxy, NOW, "prompts/list", json!({}), None).await), (404, -32601));
        // It is about tools that are not there without models.
        assert_eq!(call(&blind, NOW, "skills/list", json!({}), None).await.1["result"]["skills"], json!([]));

        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "ui.guide", "arguments": { "topic": "drawing" } } }).to_string();
        let (_, old) = ask(proxy.port, &body, None).await;
        assert!(old.contains("SVG path") && !old.contains("resultType"));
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
