//! The clipboard of the machine. News of it goes over a connection that stays
//! open; pictures and files go beside it.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::Method;
use tokio::net::TcpStream;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::{self, Message, client::IntoClientRequest, http::HeaderValue}};
use usbridge_clipboard::{Content, Event};
use usbridge_rt::{Instant, Interval, interval, timeout};

use super::{AgentClient, ApiError, TIMEOUT, beside::refused};

const SOCKET: &str = "/api/clipboard/ws";
const PING: Duration = Duration::from_secs(20);
const SILENCE: Duration = Duration::from_secs(60);

fn unreachable(error: impl std::fmt::Display) -> ApiError {
    ApiError::Unreachable(error.to_string())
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
        let event = self.agent.clipboard_event(content).await?;
        self.send(&event).await?;
        Ok(event.hash)
    }

    pub async fn get(&self, event: Event, limit: u64) -> Result<Option<Content>, ApiError> {
        self.agent.clipboard_content(event, limit).await
    }
}
