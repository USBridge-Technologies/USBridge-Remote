//! An engine that only remembers what it is told.

use std::{collections::HashMap, convert::Infallible, path::{Path, PathBuf}, sync::{Arc, Mutex}};

use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, Response, body::{Bytes, Incoming}, service::service_fn};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

use crate::transport::Stream;

type State = Arc<Mutex<HashMap<String, Value>>>;

pub struct Fake {
    path: PathBuf,
    state: State,
    server: tokio::task::JoinHandle<()>,
}

/// A place of its own for each `name` and process.
pub fn path(name: &str) -> PathBuf {
    let name = format!("usbridge-agent-fake-{}-{name}", std::process::id());
    if cfg!(windows) { PathBuf::from(format!(r"\\.\pipe\{name}")) } else { std::env::temp_dir().join(name) }
}

/// The address is one a real agent on this machine never has.
fn defaults() -> HashMap<String, Value> {
    let of = |value: Value| json!({ "value": value });
    [
        ("/config", json!({ "ListenHost": "192.168.1.40", "HTTPPort": 18080, "TLSPort": 18443, "MasterKey": "fake-key", "SunshinePort": 47990 })),
        ("/token/streamer-running", of(true.into())),
        ("/token/session-active", of(false.into())),
        ("/token/streamer-name", of("USBridge Streamer".into())),
        ("/token/entitlement-status", json!({ "linked": true, "tier": "free", "active_backend": "rustshine", "rustshine_staged": true, "rustshine_version": "v1.9.0", "webrtc_enabled": true })),
        ("/token/streamer-auto-update", of(true.into())),
        ("/token/nvidia-power-mode", of("max".into())),
        ("/token/access/budget", json!({ "used": 0, "limit": 2 })),
        ("/token/security/status", json!({})),
        ("/token/usb-driver-status", json!({ "available": true, "sessions": null })),
        ("/token/account-status", json!({})),
        ("/token/cert-status", json!({})),
        ("/ts/status", json!({ "Running": true, "Peers": null })),
        ("/token/access/list", json!([])),
    ]
    .into_iter()
    .map(|(path, answer)| (path.to_owned(), answer))
    .collect()
}

fn answer(state: &State, method: &Method, path: &str, body: &Value) -> Result<Value, String> {
    let mut state = state.lock().unwrap();
    if method == Method::GET {
        // Settings that are off, and lists that Go leaves empty.
        let empty = if path.starts_with("/perms/") || path.contains("supported") { json!({ "value": false }) } else { Value::Null };
        return Ok(state.get(path).cloned().unwrap_or(match path {
            "/agent-update/channel" => json!({ "test": false }),
            "/agent-update/status" => json!({}),
            "/token/streamer-channel" => json!({ "channel": "release" }),
            "/token/admin-credentials" => json!({ "user": "", "pass": "" }),
            "/token/access/active" | "/token/guest-pending" | "/token/clients" | "/token/apps" | "/token/gpus" => Value::Null,
            "/token/device-hostname" | "/token/sunshine-stream-host" => json!({ "value": "" }),
            "/token/remote-window-lock" | "/token/nvenc-two-pass" => json!({ "value": false }),
            _ => empty,
        }));
    }
    match path {
        "/token/pin" if body["pin"].as_str().is_none_or(|p| p.len() != 4) => Err("the PIN has four digits".into()),
        "/token/access/create" => {
            let shares = state.entry("/token/access/list".into()).or_insert(json!([]));
            let list = shares.as_array_mut().unwrap();
            let id = format!("share{}", list.len() + 1);
            let share = json!({ "id": id, "label": body["label"], "policy": body["policy"], "local": true, "local_secret": "00ff", "role": "custom", "require_consent": body["require_consent"], "created_at": 1 });
            list.push(share.clone());
            Ok(json!({ "share": share, "token": format!("usbloc1.{id}.00ff") }))
        }
        "/token/stream-capture-mode" => Ok(json!({ "kind": body["kind"], "mode": "" })),
        "/token/security/verify-pin" => Ok(json!({ "value": body["value"] == "1234" })),
        "/agent-update/check" => Ok(json!({})),
        "/ts/login" => Ok(json!({ "url": "" })),
        _ => {
            state.insert(path.to_owned(), body.clone());
            Ok(if path == "/token/apps" { json!({ "pending": false }) } else { json!({}) })
        }
    }
}

async fn serve(stream: Box<dyn Stream>, state: State) {
    let service = service_fn(move |request: Request<Incoming>| {
        let state = state.clone();
        async move {
            let (parts, body) = request.into_parts();
            let body = body.collect().await.map(|b| b.to_bytes()).unwrap_or_default();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let (status, text) = match answer(&state, &parts.method, parts.uri.path(), &body) {
                Ok(value) => (200, value),
                Err(why) => (500, json!({ "error": why })),
            };
            Ok::<_, Infallible>(Response::builder().status(status).body(Full::new(Bytes::from(text.to_string()))).unwrap())
        }
    });
    let _ = hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
}

impl Fake {
    /// Answers until dropped. Needs a runtime.
    pub fn start(name: &str) -> Self {
        let (path, state) = (path(name), State::new(Mutex::new(defaults())));
        let server = tokio::spawn(accept(listen(&path), path.clone(), state.clone()));
        Self { path, state, server }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives this answer to `path` from now on.
    pub fn set(&self, path: &str, answer: Value) {
        self.state.lock().unwrap().insert(path.to_owned(), answer);
    }

    pub fn get(&self, path: &str) -> Option<Value> {
        self.state.lock().unwrap().get(path).cloned()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.server.abort();
    }
}

#[cfg(windows)]
type Listener = tokio::net::windows::named_pipe::NamedPipeServer;
#[cfg(unix)]
type Listener = tokio::net::UnixListener;

#[cfg(windows)]
fn listen(path: &Path) -> Listener {
    tokio::net::windows::named_pipe::ServerOptions::new().first_pipe_instance(true).create(path).unwrap()
}

#[cfg(unix)]
fn listen(path: &Path) -> Listener {
    let _ = std::fs::remove_file(path);
    tokio::net::UnixListener::bind(path).unwrap()
}

#[cfg(windows)]
async fn accept(mut pipe: Listener, path: PathBuf, state: State) {
    while pipe.connect().await.is_ok() {
        // There is always a free end.
        let next = tokio::net::windows::named_pipe::ServerOptions::new().create(&path).unwrap();
        tokio::spawn(serve(Box::new(std::mem::replace(&mut pipe, next)), state.clone()));
    }
}

#[cfg(unix)]
async fn accept(listener: Listener, _path: PathBuf, state: State) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve(Box::new(stream), state.clone()));
    }
}
