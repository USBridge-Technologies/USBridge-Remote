//! Keys and the mouse of a client.

use std::{io, sync::{Arc, atomic::{AtomicU64, Ordering::Relaxed}}, time::{Duration, Instant}};

use axum::{Extension, body::Bytes, extract::{State, WebSocketUpgrade, ws::{Message, WebSocket}}, http::{Method, StatusCode}, response::Response};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{MissedTickBehavior, interval, sleep};
use usbridge_agent_admin::types::Caps;
use usbridge_agent_host::{input::{self as host, FAR, Input}, screens::Area};

use super::{Api, guard::Caller, reply::{fail, ok, parse}};
use crate::{Engine, engine::lock};

/// Somebody who holds a button must show every so often that they are there.
const HELD_PING: Duration = Duration::from_secs(1);
const HELD_SILENCE: Duration = Duration::from_secs(4);
pub(super) const PING: Duration = Duration::from_secs(25);
pub(super) const SILENCE: Duration = Duration::from_secs(90);
/// The same for single requests, which have no connection to watch.
const HELD_ALONE: Duration = Duration::from_secs(5);

/// How soon to notice that a monitor has moved.
const MOVES: Duration = Duration::from_secs(5);

/// A number nobody else has.
pub(super) fn new_owner() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Relaxed) + 1
}

impl Engine {
    /// Systems may take their time over it.
    async fn act(self: &Arc<Self>, work: impl FnOnce(&mut Input) -> io::Result<()> + Send + 'static) -> io::Result<()> {
        let engine = self.clone();
        tokio::task::spawn_blocking(move || work(&mut lock(&engine.input))).await.map_err(io::Error::other)?
    }

    pub(super) async fn let_go(self: &Arc<Self>, who: Option<u64>, for_at_least: Duration) {
        if let Err(error) = self.act(move |input| input.let_go(who, for_at_least)).await {
            tracing::warn!(target: "input", %error, "a mouse button may be stuck");
        }
    }
}

/// What the client asks for makes no sense, or the system does not do it.
fn failed(code: &str, error: &io::Error) -> Response {
    let status = match error.kind() {
        io::ErrorKind::InvalidInput => StatusCode::BAD_REQUEST,
        io::ErrorKind::Unsupported => StatusCode::NOT_IMPLEMENTED,
        io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    fail(status, code, &error.to_string())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(super) enum Keys {
    Key { key_code: u8 },
    Combo { modifiers: u8, key_code: u8 },
    Text { text: String },
}

pub(super) async fn press(engine: &Arc<Engine>, keys: Keys) -> io::Result<()> {
    engine.act(move |input| match keys {
        Keys::Key { key_code } => input.key(key_code),
        Keys::Combo { modifiers, key_code } => input.combination(modifiers, key_code),
        Keys::Text { text } => input.text(&text),
    }).await
}

pub(super) async fn keyboard(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    press(&api.engine, parse(&body)?).await.map_err(|e| failed("keyboard_failed", &e))?;
    Ok(ok("keyboard_ok", ()))
}

pub(super) async fn layout(method: Method, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        lang: String,
    }
    let wanted = if method == Method::POST { Some(parse::<Wanted>(&body)?.lang) } else { None };
    let layout = tokio::task::spawn_blocking(move || wanted.map_or_else(host::layout, |lang| host::set_layout(lang.trim())));
    let layout = layout.await.map_err(io::Error::other).flatten();
    let layout = layout.map_err(|e| {
        let code = match e.kind() {
            io::ErrorKind::Unsupported => "keyboard_layout_unsupported",
            io::ErrorKind::NotFound => "keyboard_layout_not_configured",
            _ => "keyboard_layout_failed",
        };
        failed(code, &e)
    })?;
    Ok(ok("keyboard_layout", json!({ "layout": layout })))
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct Mouse {
    action: String,
    dx: i32,
    dy: i32,
    button: u8,
    scroll: i32,
    x: i64,
    y: i64,
    button_state: u8,
}

impl Mouse {
    /// There, with these buttons held.
    pub(super) fn at((x, y): (i64, i64), button_state: u8) -> Self {
        Self { action: "absolute".into(), x, y, button_state, ..Self::default() }
    }

    /// Says where the pointer is and what is held, not what has changed.
    fn is_absolute(&self) -> bool {
        matches!(self.action.as_str(), "touch" | "touch_position" | "absolute_event" | "absolute")
    }

    fn act(&self, by: u64, on: Option<Area>, input: &mut Input) -> io::Result<()> {
        match self.action.as_str() {
            "move" => input.move_by(self.dx, self.dy),
            "click" => input.click(self.button),
            "scroll" => input.wheel(self.scroll),
            "action" => {
                input.move_by(self.dx, self.dy)?;
                if self.button != 0 {
                    input.click(self.button)?;
                }
                input.wheel(self.scroll)
            }
            _ if self.is_absolute() => {
                let place = |at: i64| at.clamp(0, FAR.into()) as u16;
                input.point(by, self.button_state, (place(self.x), place(self.y)), self.scroll, on)
            }
            // Newer clients may know more.
            _ => Ok(()),
        }
    }
}

/// One action by itself. Nobody watches whether its buttons are let go.
pub(super) async fn use_mouse(engine: &Arc<Engine>, mouse: Mouse) -> io::Result<()> {
    let (by, holds) = (new_owner(), mouse.is_absolute() && mouse.button_state != 0);
    if mouse.is_absolute() && engine.display.streamed().is_none() {
        engine.find_streamed().await;
    }
    let on = engine.display.streamed();
    engine.act(move |input| mouse.act(by, on, input)).await?;
    if holds {
        let engine = engine.clone();
        tokio::spawn(async move {
            sleep(HELD_ALONE).await;
            engine.let_go(Some(by), HELD_ALONE).await;
        });
    }
    Ok(())
}

pub(super) async fn mouse(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    use_mouse(&api.engine, parse(&body)?).await.map_err(|e| failed("mouse_failed", &e))?;
    Ok(ok("mouse_ok", json!({})))
}

pub(super) async fn mouse_socket(State(api): State<Arc<Api>>, Extension(caller): Extension<Caller>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(async move |socket| {
        let by = new_owner();
        // A client that comes back holds nothing any more.
        api.engine.let_go(None, Duration::ZERO).await;
        api.engine.find_streamed().await;
        follow(&api.engine, &caller, by, socket).await;
        api.engine.let_go(Some(by), Duration::ZERO).await;
    })
}

/// Until the client leaves, falls silent or may not do it any more.
async fn follow(engine: &Arc<Engine>, caller: &Caller, by: u64, mut socket: WebSocket) {
    let mut tick = interval(HELD_PING);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let (mut seen, mut pinged, mut looked) = (Instant::now(), Instant::now(), Instant::now());
    loop {
        tokio::select! {
            message = socket.recv() => {
                let Some(Ok(message)) = message else { return };
                seen = Instant::now();
                let Message::Text(text) = message else { continue };
                if !caller.still_may(engine, Caps::INPUT) {
                    return;
                }
                let done = match serde_json::from_str::<Mouse>(&text) {
                    Ok(mouse) => {
                        let on = engine.display.streamed();
                        engine.act(move |input| mouse.act(by, on, input)).await
                    }
                    Err(error) => Err(error.into()),
                };
                let answer: Value = match done {
                    Ok(()) => json!({ "success": true, "message": "ok", "data": {} }),
                    Err(error) => json!({ "success": false, "error": "mouse_failed", "details": error.to_string() }),
                };
                if socket.send(Message::text(answer.to_string())).await.is_err() {
                    return;
                }
            }
            _ = tick.tick() => {
                let holds = lock(&engine.input).holds(by);
                if seen.elapsed() > if holds { HELD_SILENCE } else { SILENCE } || !caller.still_may(engine, Caps::INPUT) {
                    return;
                }
                // The monitor may have got another size or place.
                if looked.elapsed() > MOVES && seen.elapsed() < MOVES {
                    looked = Instant::now();
                    let engine = engine.clone();
                    tokio::spawn(async move { engine.find_streamed().await });
                }
                if holds || pinged.elapsed() >= PING {
                    pinged = Instant::now();
                    if socket.send(Message::Ping(Bytes::new())).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use usbridge_agent_host::input::Notes;

    use super::*;

    fn act(json: Value) -> (io::Result<()>, Vec<String>) {
        let notes = Notes::default();
        let mouse: Mouse = serde_json::from_value(json).unwrap();
        (mouse.act(1, None, &mut Input::new(Box::new(notes.clone()))), notes.take())
    }

    #[test]
    fn everything_a_mouse_does() {
        for (json, does) in [
            (json!({ "action": "move", "dx": -3, "dy": 4 }), vec!["by -3 4"]),
            (json!({ "action": "click", "button": 2 }), vec!["+Right", "-Right"]),
            (json!({ "action": "scroll", "scroll": -1 }), vec!["wheel -1"]),
            (json!({ "action": "action", "dx": 1, "button": 1, "scroll": 2 }), vec!["by 1 0", "+Left", "-Left", "wheel 2"]),
            (json!({ "action": "touch", "x": 90000, "y": -5, "button_state": 1 }), vec!["to 32767 0", "+Left"]),
            (json!({ "action": "something new" }), vec![]),
        ] {
            let (done, did) = act(json);
            assert!(done.is_ok());
            assert_eq!(did, does);
        }
        assert!(act(json!({ "action": "click" })).0.is_err());
    }

    #[test]
    fn keys_need_what_belongs_to_them() {
        assert!(parse::<Keys>(br#"{"action":"key","key_code":4}"#).is_ok());
        for wrong in [r#"{"action":"key"}"#, r#"{"action":"combo","key_code":4}"#, r#"{"action":"dance"}"#] {
            assert!(parse::<Keys>(wrong.as_bytes()).is_err(), "{wrong}");
        }
    }
}
