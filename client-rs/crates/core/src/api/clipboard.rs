//! The clipboard of the machine. News of it goes over a connection that stays
//! open; pictures and files go beside it.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use reqwest::{Method, StatusCode};
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::{self, Message, client::IntoClientRequest, http::HeaderValue}};
use usbridge_clipboard::{Content, Event};
use usbridge_rt::{Instant, Interval, interval, timeout};

use super::{AgentClient, ApiError, TIMEOUT};

const SOCKET: &str = "/api/clipboard/ws";
/// For a large file over a slow network.
const TRANSFER: Duration = Duration::from_secs(600);
const PING: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(60);

fn unreachable(error: impl std::fmt::Display) -> ApiError {
    ApiError::Unreachable(error.to_string())
}

fn refused(status: StatusCode) -> ApiError {
    match status {
        StatusCode::NOT_FOUND | StatusCode::NOT_IMPLEMENTED => ApiError::Unsupported,
        StatusCode::UNAUTHORIZED => ApiError::Unauthorized,
        _ => ApiError::Refused { status: status.as_u16(), message: format!("The agent answered HTTP {}.", status.as_u16()) },
    }
}

pub struct ClipboardLine {
    agent: AgentClient,
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    ping: Interval,
    heard: Instant,
}

impl AgentClient {
    pub async fn clipboard(&self) -> Result<ClipboardLine, ApiError> {
        let url = self.0.base.replacen("http", "ws", 1) + SOCKET;
        let mut request = url.into_client_request().map_err(unreachable)?;
        for (name, value) in self.signature(&Method::GET, SOCKET, b"") {
            request.headers_mut().insert(name, HeaderValue::try_from(value).map_err(unreachable)?);
        }
        let connected = timeout(TIMEOUT, connect_async(request)).await.map_err(|_| unreachable("timed out"))?;
        let (socket, _) = connected.map_err(|error| match error {
            tungstenite::Error::Http(answer) => refused(answer.status()),
            other => unreachable(other),
        })?;
        Ok(ClipboardLine { agent: self.clone(), socket, ping: interval(PING), heard: Instant::now() })
    }
}

impl ClipboardLine {
    /// `None` once the connection is over. Nothing is lost if it is dropped
    /// while it waits.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            tokio::select! {
                message = self.socket.next() => {
                    let message = message?.ok()?;
                    self.heard = Instant::now();
                    if let Message::Text(text) = message {
                        match serde_json::from_str(&text) {
                            Ok(event) => return Some(event),
                            Err(error) => tracing::debug!(target: "clipboard", %error, "not understood"),
                        }
                    }
                }
                _ = self.ping.tick() => {
                    if self.heard.elapsed() > SILENCE {
                        return None;
                    }
                    self.socket.send(Message::Ping(Default::default())).await.ok()?;
                }
            }
        }
    }

    pub async fn send(&mut self, event: &Event) -> Result<(), ApiError> {
        let text = serde_json::to_string(event).expect("plain data");
        self.socket.send(Message::text(text)).await.map_err(unreachable)
    }

    /// Returns the hash the machine knows it by.
    pub async fn put(&mut self, content: &Content) -> Result<String, ApiError> {
        let mut id = [0; 16];
        rand::thread_rng().fill_bytes(&mut id);
        let id = hex::encode(id);
        let mut beside = None;
        let event = Event::of(content, |data| {
            beside = Some(data.into_owned());
            Ok::<_, ApiError>(id.clone())
        })?;
        if let Some(data) = beside {
            // Signed without the body: that is large.
            let request = self.agent.signed(Method::PUT, &blob(&id), b"").timeout(TRANSFER);
            let status = request.header("Content-Type", "application/octet-stream").body(data).send().await?.status();
            if !status.is_success() {
                return Err(refused(status));
            }
        }
        self.send(&event).await?;
        Ok(event.hash)
    }

    /// What an event told of. `None` for what this client does not know, or
    /// what has more than `limit` bytes.
    pub async fn get(&self, event: Event, limit: u64) -> Result<Option<Content>, ApiError> {
        let mut beside = Vec::new();
        if event.has_more() {
            // It names a place on the agent, and nothing else.
            if event.blob_id.is_empty() || !event.blob_id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(ApiError::Malformed("no place to fetch it from".into()));
            }
            let mut answer = self.agent.signed(Method::GET, &blob(&event.blob_id), b"").timeout(TRANSFER).send().await?;
            if !answer.status().is_success() {
                return Err(refused(answer.status()));
            }
            while let Some(part) = answer.chunk().await? {
                beside.extend_from_slice(&part);
                if beside.len() as u64 > limit {
                    return Ok(None);
                }
            }
        }
        event.content(beside).map_err(|e| ApiError::Malformed(e.to_string()))
    }
}

fn blob(id: &str) -> String {
    format!("/api/clipboard/blob/{id}")
}
