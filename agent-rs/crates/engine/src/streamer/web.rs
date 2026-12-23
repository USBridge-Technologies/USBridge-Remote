//! Asks a running streamer things over the web page it has for its owner.

use std::time::Duration;

use reqwest::{Client as Http, Method, RequestBuilder, Response, StatusCode, header::HeaderMap};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use super::{StreamerError, kind::{Family, Kind}, picture::Colors};
use crate::net;

type Result<T, E = StreamerError> = std::result::Result<T, E>;

/// How long a client that shows a PIN may need to get to the streamer.
const KNOCK: Duration = Duration::from_secs(5);
/// Sunshine answers a PIN only when the client is done.
const PAIRING: Duration = Duration::from_secs(30);

pub fn http() -> Http {
    // Its certificate is one it made itself, and it is on this computer.
    Http::builder().danger_accept_invalid_certs(true).no_proxy().timeout(Duration::from_secs(5)).build().expect("a client without files of its own")
}

/// What a paired client is allowed to, in Vibepollo's numbers.
pub mod rights {
    pub const GAMEPAD: u32 = 1 << 8;
    pub const TOUCH: u32 = 1 << 9;
    pub const PEN: u32 = 1 << 10;
    pub const MOUSE: u32 = 1 << 11;
    pub const KEYBOARD: u32 = 1 << 12;
    pub const CLIPBOARD_IN: u32 = 1 << 16;
    pub const CLIPBOARD_OUT: u32 = 1 << 17;
    pub const FILES: u32 = 3 << 18;
    pub const LIST: u32 = 1 << 24;
    pub const VIEW: u32 = 1 << 25;
    pub const LAUNCH: u32 = 1 << 26;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paired {
    pub id: String,
    pub name: String,
}

#[derive(Clone)]
pub struct Web {
    pub kind: Kind,
    pub port: u16,
    pub password: String,
    pub http: Http,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Knocking {
    id: String,
    name: Option<String>,
    uniqueid: String,
    fingerprint: String,
    peer_ip: String,
}

impl Web {
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let request = self.http.request(method, format!("https://127.0.0.1:{}{path}", self.port));
        match self.kind.family() {
            Family::Punktfunk => request.bearer_auth(&self.password),
            _ => request.basic_auth(self.kind.login(), Some(&self.password)),
        }
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response> {
        let response = request.send().await.map_err(|error| StreamerError::Silent(error.without_url().to_string()))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let why = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["error"].as_str().map(str::to_owned)).unwrap_or_else(|| text.chars().take(200).collect());
        Err(StreamerError::Refused(if why.trim().is_empty() { status.to_string() } else { why }))
    }

    async fn get<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T> {
        self.send(self.request(Method::GET, path)).await?.json().await.map_err(|_| StreamerError::Unclear)
    }

    /// Newer Sunshines take a change only with a token of theirs.
    async fn change(&self, path: &str, body: &Value) -> Result<Response> {
        self.send(self.request(Method::POST, path).headers(self.token().await).json(body).timeout(PAIRING)).await
    }

    async fn token(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if self.kind.family() == Family::Sunshine
            && let Ok(answer) = self.get::<Value>("/api/csrf-token").await
            && let Some(token) = answer["csrf_token"].as_str().and_then(|t| t.parse().ok())
        {
            headers.insert("x-csrf-token", token);
        }
        headers
    }

    /// It listens.
    pub async fn ready(&self) -> bool {
        net::is_open(self.port).await
    }

    /// None if this streamer cannot tell.
    pub async fn in_session(&self) -> Option<bool> {
        match self.kind.family() {
            Family::Usbridge => self.get::<Value>("/api/status").await.ok()?["session_active"].as_bool(),
            Family::Sunshine => self.get::<Value>("/api/session-status").await.ok()?["session_active"].as_bool(),
            Family::Punktfunk => Some(self.get::<Value>("/api/v1/status").await.ok()?["active_sessions"].as_u64()? > 0),
        }
    }

    pub async fn colors(&self) -> Result<Colors> {
        self.get("/api/status").await
    }

    pub async fn clients(&self) -> Result<Vec<Paired>> {
        let text = |v: &Value| v.as_str().filter(|t| !t.is_empty()).map(str::to_owned);
        let (list, id) = match self.kind.family() {
            Family::Usbridge => {
                let mut answer: Value = self.get("/api/clients/list").await?;
                (if answer.is_array() { answer } else { answer["named"].take() }, "uniqueid")
            }
            Family::Sunshine => (self.get::<Value>("/api/clients/list").await?["named_certs"].take(), "uuid"),
            Family::Punktfunk => (self.get("/api/v1/clients").await?, "fingerprint"),
        };
        let Value::Array(list) = list else { return Ok(Vec::new()) };
        Ok(list.iter().filter_map(|c| {
            let id = text(&c[id])?;
            Some(Paired { name: ["name", "label", "subject"].into_iter().find_map(|k| text(&c[k])).unwrap_or_else(|| id.clone()), id })
        }).collect())
    }

    /// The client that waits for its PIN. None if this Sunshine is too old to
    /// tell.
    async fn knocking(&self, path: &str, key: &str) -> Result<Option<Knocking>> {
        let until = Instant::now() + KNOCK;
        loop {
            let answer: Value = match self.get(path).await {
                Ok(answer) => answer,
                Err(error @ StreamerError::Silent(_)) => return Err(error),
                Err(_) => return Ok(None),
            };
            let Some(list) = answer.get(key).and_then(Value::as_array) else { return Ok(None) };
            if let Some(last) = list.last() {
                return Ok(Some(serde_json::from_value(last.clone()).map_err(|_| StreamerError::Unclear)?));
            }
            if Instant::now() > until {
                return Err(StreamerError::NobodyPairs);
            }
            sleep(Duration::from_millis(250)).await;
        }
    }

    pub async fn submit_pin(&self, pin: &str) -> Result<()> {
        match self.kind.family() {
            Family::Usbridge => self.change("/api/pin", &json!({ "pin": pin })).await.map(drop),
            Family::Punktfunk => {
                let who = self.knocking("/api/v1/pair", "pending").await?.ok_or(StreamerError::NobodyPairs)?;
                self.change("/api/v1/pair/pin", &json!({ "pin": pin, "uniqueid": who.uniqueid, "fingerprint": who.fingerprint, "peer_ip": who.peer_ip })).await.map(drop)
            }
            Family::Sunshine => {
                let who = self.knocking("/api/pin", "pairings").await?.unwrap_or_default();
                let name = who.name.filter(|n| !n.is_empty()).unwrap_or_else(|| "USBridge Client".into());
                let mut body = json!({ "pin": pin, "name": name });
                if !who.id.is_empty() {
                    body["pairing_id"] = who.id.into();
                }
                let answer: Value = self.change("/api/pin", &body).await?.json().await.unwrap_or_default();
                if answer["status"] == false { Err(StreamerError::WrongPin) } else { Ok(()) }
            }
        }
    }

    pub async fn unpair(&self, id: &str) -> Result<()> {
        match self.kind.family() {
            Family::Usbridge => self.change("/api/clients/unpair", &json!({ "uniqueid": id })).await.map(drop),
            Family::Sunshine => self.change("/api/clients/unpair", &json!({ "uuid": id })).await.map(drop),
            Family::Punktfunk => {
                let answer = self.request(Method::DELETE, &format!("/api/v1/clients/{id}")).send().await.map_err(|e| StreamerError::Silent(e.without_url().to_string()))?;
                if answer.status().is_success() || answer.status() == StatusCode::NOT_FOUND { Ok(()) } else { Err(StreamerError::Refused(answer.status().to_string())) }
            }
        }
    }

    pub async fn limit(&self, id: &str, name: &str, rights: u32) -> Result<()> {
        self.change("/api/clients/update", &json!({ "uuid": id, "name": name, "perm": rights })).await.map(drop)
    }
}
