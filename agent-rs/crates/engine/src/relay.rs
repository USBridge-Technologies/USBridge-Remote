//! Lets a browser reach the USBridge Streamer when it cannot reach this
//! computer: the USBridge server hands its offer over and takes the answer
//! back. The picture never goes that way.

use std::{sync::Arc, time::Duration};

use axum::http::{HeaderMap, HeaderName, HeaderValue};
use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{sync::mpsc, time::{Instant, interval, sleep}};
use tokio_tungstenite::tungstenite::{Error, Message, protocol::WebSocketConfig};

use crate::{Engine, api::browser::is_of_connection, config::apart, hwid, streamer::kind::Kind};

const LOOK: Duration = Duration::from_secs(15);
const REFUSED: Duration = Duration::from_secs(5 * 60);
const PING: Duration = Duration::from_secs(30);
const SILENT: Duration = Duration::from_secs(100);
const PATIENCE: Duration = Duration::from_secs(20);
const LARGEST: usize = 1 << 20;
/// Offers being answered at the same time.
const AT_ONCE: usize = 16;
const OFFER: &str = "/webrtc/offer";

#[derive(Deserialize)]
struct Offer {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    request_id: String,
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
}

impl Engine {
    /// The paid plans have it, and guests, whoever invites them.
    fn wants_relay(&self) -> bool {
        // The server keeps one connection for a computer: the other agent's.
        apart().is_none()
            && self.config().signal_relay()
            && !hwid::get().is_empty()
            && self.streamer.kind() == Kind::Usbridge
            && self.streamer.running()
            && (self.paid() || self.access.list().iter().any(|s| s.live(Utc::now().timestamp())))
    }

    pub(crate) async fn look_after_relay(self: Arc<Self>) {
        let mut license = self.account.license_changes();
        loop {
            let mut pause = LOOK;
            if self.wants_relay() {
                match self.clone().relay().await {
                    Ok(()) => {}
                    Err(Error::Http(answer)) if [403, 429].contains(&answer.status().as_u16()) => {
                        tracing::info!(target: "relay", status = %answer.status(), "the server does not want this computer now");
                        pause = REFUSED;
                    }
                    Err(error) => tracing::warn!(target: "relay", %error, "distant browsers cannot come for a while"),
                }
            }
            tokio::select! {
                () = sleep(pause) => {}
                _ = license.changed() => {}
            }
        }
    }

    /// Until the connection ends or nobody needs it.
    async fn relay(self: Arc<Self>) -> Result<(), Error> {
        let base = &self.cloud.sources.backend;
        // `http` becomes `ws`, `https` becomes `wss`.
        let url = format!("{}/v1/webrtc/signal-relay/connect?hw_id={}", base.replacen("http", "ws", 1), hwid::get());
        let limits = WebSocketConfig::default().max_message_size(Some(LARGEST)).max_frame_size(Some(LARGEST));
        let (mut socket, _) = tokio_tungstenite::connect_async_with_config(url, Some(limits), true).await?;
        tracing::info!(target: "relay", "distant browsers can come");
        let (answers, mut ready) = mpsc::channel::<Value>(AT_ONCE);
        let mut ping = interval(PING);
        let mut heard = Instant::now();
        loop {
            tokio::select! {
                message = socket.next() => {
                    heard = Instant::now();
                    match message {
                        Some(Ok(Message::Text(text))) => {
                            // One place is held until the answer is there.
                            let Ok(place) = answers.clone().try_reserve_owned() else { continue };
                            let engine = self.clone();
                            tokio::spawn(async move {
                                if let Some(answer) = engine.answer(text.as_bytes()).await {
                                    place.send(answer);
                                }
                            });
                        }
                        Some(Ok(Message::Close(_))) | None => return Ok(()),
                        Some(Ok(_)) => {}
                        Some(Err(error)) => return Err(error),
                    }
                }
                Some(answer) = ready.recv() => socket.send(Message::text(answer.to_string())).await?,
                _ = ping.tick() => {
                    if !self.wants_relay() || heard.elapsed() > SILENT {
                        return socket.close(None).await;
                    }
                    socket.send(Message::Ping(Default::default())).await?;
                }
            }
        }
    }

    async fn answer(&self, message: &[u8]) -> Option<Value> {
        let offer: Offer = serde_json::from_slice(message).ok().filter(|o: &Offer| o.kind == "offer" && !o.request_id.is_empty())?;
        let id = offer.request_id.clone();
        Some(match self.pass_offer(offer, message).await {
            Ok(sdp) => json!({ "type": "answer", "request_id": id, "sdp": sdp }),
            Err(why) => json!({ "type": "error", "request_id": id, "message": why }),
        })
    }

    async fn pass_offer(&self, offer: Offer, message: &[u8]) -> Result<String, String> {
        let mut headers = HeaderMap::new();
        for (name, value) in offer.headers {
            if let (Ok(name), Ok(value)) = (HeaderName::try_from(name), HeaderValue::try_from(value))
                && !is_of_connection(&name)
            {
                headers.insert(name, value);
            }
        }
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        let is_owner = !headers.contains_key("x-guest-ticket") && !headers.contains_key("x-access-token-id");
        self.authorize_offer("POST", OFFER, &mut headers, message).map_err(|(_, code)| code.to_owned())?;
        if is_owner {
            self.sign_relayed("POST", OFFER, &mut headers, message);
        }
        let (http, streamer) = self.streamer.signalling().map_err(|e| e.to_string())?;
        let answer = http.post(streamer + OFFER).headers(headers).timeout(PATIENCE).body(message.to_vec()).send().await.map_err(|e| e.without_url().to_string())?;
        let status = answer.status();
        let body = answer.bytes().await.map_err(|e| e.without_url().to_string())?;
        #[derive(Deserialize)]
        struct Answer {
            sdp: String,
        }
        if !status.is_success() {
            return Err(format!("the streamer answered {status}"));
        }
        serde_json::from_slice::<Answer>(&body).map(|a| a.sdp).map_err(|_| "the streamer's answer makes no sense".into())
    }
}
