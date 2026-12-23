//! Lets an AI assistant see and use this computer: the Model Context
//! Protocol, which is JSON-RPC, in single requests. Only the owner's client
//! gets here.

use std::{sync::{Arc, LazyLock}, time::Duration};

use axum::{Json, body::Bytes, extract::State, http::StatusCode, response::{IntoResponse, Response}};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::sleep;
use usbridge_agent_host::{input::FAR, screens::Picture};

use super::{Api, device, input::{self, Keys, Mouse}};

const VERSION: &str = "2024-11-05";
const NOTES: &str = "usbridge://instructions";
const PRESS: Duration = Duration::from_millis(50);
const BETWEEN_CLICKS: Duration = Duration::from_millis(80);
const LONGEST_WAIT: u64 = 5000;
/// In percent of the screen: more than a blinking cursor.
const VISIBLE: f64 = 0.05;

static TOOLS: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("mcp/tools.json")).expect("our own file"));

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    params: Value,
}

/// What JSON-RPC and HTTP call it when a request makes no sense.
struct Refusal(StatusCode, i32, String);

fn invalid(why: impl ToString) -> Refusal {
    Refusal(StatusCode::BAD_REQUEST, -32602, why.to_string())
}

pub(super) async fn answer(State(api): State<Arc<Api>>, body: Bytes) -> Response {
    let (id, done) = match serde_json::from_slice::<Request>(&body) {
        // Nobody waits for an answer.
        Ok(request) if request.method.starts_with("notifications/") => return StatusCode::ACCEPTED.into_response(),
        Ok(request) => {
            tracing::info!(target: "mcp", method = request.method, "asked");
            (request.id, act(&api, &request.method, request.params).await)
        }
        Err(error) => (Value::Null, Err(Refusal(StatusCode::BAD_REQUEST, -32700, error.to_string()))),
    };
    match done {
        Ok(result) => Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response(),
        Err(Refusal(status, code, message)) => (status, Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }))).into_response(),
    }
}

async fn act(api: &Api, method: &str, params: Value) -> Result<Value, Refusal> {
    #[derive(Deserialize)]
    struct Call {
        name: String,
        #[serde(default)]
        arguments: Value,
    }
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": VERSION,
            "capabilities": { "tools": {}, "resources": {} },
            "serverInfo": { "name": "usbridge-agent", "version": env!("CARGO_PKG_VERSION") },
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": *TOOLS })),
        "tools/call" => {
            let Call { name, arguments } = serde_json::from_value(params).map_err(invalid)?;
            // A tool that fails is an answer too: the assistant reads why.
            Ok(match call(api, &name, arguments).await.ok_or_else(|| invalid(format!("there is no tool {name}")))? {
                Ok(content) => json!({ "content": content }),
                Err(why) => json!({ "content": [text(why)], "isError": true }),
            })
        }
        "resources/list" => Ok(json!({ "resources": [{ "uri": NOTES, "name": "How to use the agent", "mimeType": "text/markdown" }] })),
        "resources/read" if params["uri"] == NOTES => Ok(json!({ "contents": [{ "uri": NOTES, "mimeType": "text/markdown", "text": include_str!("mcp/instructions.md") }] })),
        "resources/read" => Err(Refusal(StatusCode::NOT_FOUND, -32602, "there is no such resource".into())),
        _ => Err(Refusal(StatusCode::NOT_FOUND, -32601, format!("there is no method {method}"))),
    }
}

type Done = Result<Vec<Value>, String>;

fn text(text: impl ToString) -> Value {
    json!({ "type": "text", "text": text.to_string() })
}

/// None if there is no such tool.
async fn call(api: &Api, name: &str, arguments: Value) -> Option<Done> {
    Some(match name {
        "screen.get_image" => look(api).await.map(shown),
        "keyboard.send" => match serde_json::from_value::<Keys>(arguments) {
            Ok(keys) => input::press(&api.engine, keys).await.map(|()| vec![text("ok")]).map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        },
        "mouse.action" => mouse(api, arguments).await,
        "device.info" => Ok(vec![text(device::about(api))]),
        _ => return None,
    })
}

async fn look(api: &Api) -> Result<Picture, String> {
    api.engine.find_streamed().await;
    let of = api.engine.display.streamed();
    api.engine.display.ask(move |screens| screens.picture(of)).await.map_err(|e| e.to_string())
}

fn shown(picture: Picture) -> Vec<Value> {
    vec![
        json!({ "type": "image", "data": BASE64_STANDARD.encode(&picture.png), "mimeType": "image/png" }),
        text(json!({ "width": picture.width, "height": picture.height })),
    ]
}

/// A place on a picture somebody looked at.
#[derive(Deserialize)]
struct Aim {
    x: i64,
    y: i64,
    screen_width: i64,
    screen_height: i64,
    #[serde(default = "left")]
    button: u8,
    #[serde(default)]
    capture_after_ms: u64,
    #[serde(default = "yes")]
    confirm: bool,
}

fn left() -> u8 {
    1
}

fn yes() -> bool {
    true
}

impl Aim {
    /// The same place for the mouse, whose axes are as long on any screen.
    fn place(&self) -> Result<(i64, i64), String> {
        if self.screen_width <= 0 || self.screen_height <= 0 {
            return Err("screen_width and screen_height must be more than 0".into());
        }
        let scale = |at: i64, size: i64| if size == 1 { 0 } else { at.clamp(0, size - 1) * i64::from(FAR) / (size - 1) };
        Ok((scale(self.x, self.screen_width), scale(self.y, self.screen_height)))
    }

    fn held(&self) -> Result<u8, String> {
        match self.button {
            1..=3 => Ok(1 << (self.button - 1)),
            _ => Err("the button must be 1, 2 or 3".into()),
        }
    }
}

async fn mouse(api: &Api, arguments: Value) -> Done {
    let action = arguments["action"].as_str().unwrap_or_default().to_owned();
    let clicks = match action.as_str() {
        "move_to" => 0,
        "click_at" => 1,
        "double_click_at" => 2,
        _ => {
            let mouse: Mouse = serde_json::from_value(arguments).map_err(|e| e.to_string())?;
            return input::use_mouse(&api.engine, mouse).await.map(|()| vec![text("ok")]).map_err(|e| e.to_string());
        }
    };
    let aim: Aim = serde_json::from_value(arguments).map_err(|e| e.to_string())?;
    let (place, held) = (aim.place()?, aim.held()?);
    let point = async |held| input::use_mouse(&api.engine, Mouse::at(place, held)).await.map_err(|e| e.to_string());
    if clicks == 0 {
        point(0).await?;
        if aim.capture_after_ms == 0 {
            return Ok(vec![text("ok")]);
        }
        sleep(Duration::from_millis(aim.capture_after_ms.min(LONGEST_WAIT))).await;
        return Ok(match look(api).await {
            Ok(picture) => [vec![text(json!({ "status": "ok" }))], shown(picture)].concat(),
            Err(error) => vec![text(json!({ "status": "ok", "capture_error": error }))],
        });
    }
    let before = if aim.confirm { look(api).await.ok() } else { None };
    for click in 0..clicks {
        if click > 0 {
            sleep(BETWEEN_CLICKS).await;
        }
        point(held).await?;
        sleep(PRESS).await;
        point(0).await?;
    }
    let mut result = json!({ "status": "ok" });
    if let Some(before) = before
        && let Ok(after) = look(api).await
        && let Ok(Ok(changed)) = tokio::task::spawn_blocking(move || before.changed(&after)).await
    {
        result["screen_changed_pct"] = changed.into();
        result["screen_visibly_changed"] = (changed > VISIBLE).into();
    }
    Ok(vec![text(result)])
}

#[cfg(test)]
mod tests {
    use usbridge_agent_host::{input::{Input, Notes}, screens::Stage};

    use super::*;
    use crate::{engine::{Desk, tests::engine_with}, streamer::kind::Kind};

    fn api(folder: &std::path::Path) -> (Arc<Api>, Notes) {
        let notes = Notes::default();
        let engine = engine_with(folder, Desk { screens: Box::new(Stage::with(&["DELL"])), input: Input::new(Box::new(notes.clone())), ..Desk::none() });
        // It has no monitors of its own to ask for.
        *crate::engine::lock(&engine.streamer.kind) = Kind::Rubylight;
        (Arc::new(Api { engine, limiter: Default::default() }), notes)
    }

    async fn ask(api: &Arc<Api>, request: Value) -> (u16, Value) {
        let response = answer(State(api.clone()), request.to_string().into()).await;
        let status = response.status().as_u16();
        (status, serde_json::from_slice(&axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap()).unwrap_or_default())
    }

    async fn call(api: &Arc<Api>, name: &str, arguments: Value) -> Value {
        ask(api, json!({ "id": 1, "method": "tools/call", "params": { "name": name, "arguments": arguments } })).await.1["result"].take()
    }

    #[tokio::test]
    async fn speaks_the_protocol() {
        let folder = tempfile::tempdir().unwrap();
        let (api, _) = api(folder.path());
        let (status, hello) = ask(&api, json!({ "jsonrpc": "2.0", "id": "a", "method": "initialize" })).await;
        assert_eq!((status, &hello["id"], &hello["result"]["protocolVersion"]), (200, &json!("a"), &json!(VERSION)));
        assert_eq!(ask(&api, json!({ "method": "notifications/initialized" })).await.0, 202);
        assert_eq!(ask(&api, json!({ "id": 2, "method": "tools/list" })).await.1["result"]["tools"].as_array().unwrap().len(), 4);
        assert!(ask(&api, json!({ "id": 3, "method": "resources/read", "params": { "uri": NOTES } })).await.1["result"]["contents"][0]["text"].as_str().unwrap().contains("click_at"));
        assert_eq!(ask(&api, json!({ "id": 4, "method": "dance" })).await.1["error"]["code"], -32601);
        assert_eq!(ask(&api, json!({ "id": 5, "method": "tools/call", "params": { "name": "dance" } })).await.0, 400);
        assert_eq!(ask(&api, json!(3)).await.1["error"]["code"], -32700);
    }

    #[tokio::test]
    async fn uses_keyboard_and_mouse() {
        let folder = tempfile::tempdir().unwrap();
        let (api, notes) = api(folder.path());
        assert_eq!(call(&api, "keyboard.send", json!({ "action": "key" })).await["isError"], true);
        assert_eq!(notes.take(), Vec::<String>::new());
        call(&api, "mouse.action", json!({ "action": "move", "dx": 2, "dy": 3 })).await;
        assert_eq!(notes.take(), ["by 2 3"]);
        let done = call(&api, "mouse.action", json!({ "action": "click_at", "x": 1919, "y": 0, "screen_width": 1920, "screen_height": 1080, "button": 2, "confirm": false })).await;
        assert_eq!(done["content"][0]["text"], r#"{"status":"ok"}"#);
        let did = notes.take();
        assert!(did.iter().any(|d| d == "+Right") && did.iter().any(|d| d == "-Right"), "{did:?}");
        for wrong in [json!({ "action": "click_at", "x": 1, "y": 1 }), json!({ "action": "click_at", "x": 1, "y": 1, "screen_width": 0, "screen_height": 9 }), json!({ "action": "move_to", "x": 1, "y": 1, "screen_width": 9, "screen_height": 9, "button": 4 })] {
            assert_eq!(call(&api, "mouse.action", wrong).await["isError"], true);
        }
    }

    #[test]
    fn finds_the_place() {
        let aim = |x, y| serde_json::from_value::<Aim>(json!({ "x": x, "y": y, "screen_width": 101, "screen_height": 1 })).unwrap().place().unwrap();
        assert_eq!((aim(100, 0), aim(50, 5), aim(-9, 0), aim(999, 0)), ((32767, 0), (16383, 0), (0, 0), (32767, 0)));
    }
}
