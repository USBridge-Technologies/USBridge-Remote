//! Where a browser finds the picture of the USBridge Streamer. The agent
//! passes the question on, and signs for those who have no key of their own.

use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use url::{Url, form_urlencoded::Serializer};

use super::{AgentClient, ApiError};
use crate::{crypto, http::{Answer, fetch}};

const INFO: &str = "/webtransport/info";
const OFFER: &str = "/webrtc/offer";

#[derive(Deserialize)]
struct Info {
    port: u16,
    cert_hash: String,
    path: String,
}

/// Made for one stream: the signature is good for a short time.
#[derive(Deserialize)]
struct Grant {
    #[serde(flatten)]
    info: Info,
    ts: String,
    sig: String,
    role: String,
    share: String,
}

pub struct BrowserStream {
    pub url: String,
    /// SHA-256 of the streamer's certificate, which nobody else vouches for.
    pub cert_hash: String,
}

/// A browser's offer for WebRTC, and what it would like.
#[derive(Serialize)]
pub struct Offer {
    pub sdp: String,
    pub codec: &'static str,
    pub bitrate_kbps: u32,
    pub display_cursor: bool,
}

#[derive(Deserialize)]
struct Accepted {
    sdp: String,
}

/// The body of what the streamer says, which the agent passes on as it is.
fn understood(answer: Answer) -> Result<Vec<u8>, ApiError> {
    match answer.status {
        StatusCode::OK => Ok(answer.body),
        StatusCode::UNAUTHORIZED => Err(ApiError::Unauthorized),
        StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY => Err(ApiError::Unsupported),
        status => Err(ApiError::Refused { status: status.as_u16(), message: format!("The streamer answered HTTP {}.", status.as_u16()) }),
    }
}

impl AgentClient {
    /// The streamer's answer. `Unsupported` when the machine runs another one.
    pub async fn offer(&self, offer: &Offer) -> Result<String, ApiError> {
        let body = serde_json::to_vec(offer).expect("plain data");
        // Who has a token of their own signs the offer alone.
        let signed = if self.0.credentials.token_id.is_some() { offer.sdp.as_bytes() } else { &body };
        let request = self.0.http.post(format!("{}{OFFER}", self.0.base)).timeout(super::TIMEOUT).header("Content-Type", "application/json");
        let request = self.signature(&Method::POST, OFFER, signed).into_iter().fold(request, |request, (name, value)| request.header(name, value));
        let accepted: Accepted = serde_json::from_slice(&understood(fetch(request.body(body)).await?)?).map_err(|e| ApiError::Malformed(e.to_string()))?;
        Ok(accepted.sdp)
    }

    /// `Unsupported` when the machine runs another streamer.
    pub async fn browser_stream(&self) -> Result<BrowserStream, ApiError> {
        let (info, query) = if self.0.credentials.token_id.is_some() {
            let Grant { info, ts, sig, role, share } = self.post("/api/guest/wt-grant", &serde_json::json!({})).await?;
            (info, vec![("ts", ts), ("sig", sig), ("role", role), ("share", share)])
        } else {
            // Signed as it is: the streamer knows no numbers made up for a request.
            let request = self.0.http.get(format!("{}{INFO}", self.0.base)).timeout(super::TIMEOUT);
            let request = self.signature(&Method::GET, INFO, b"").into_iter().fold(request, |request, (name, value)| request.header(name, value));
            let body = understood(fetch(request).await?)?;
            let info: Info = serde_json::from_slice(&body).map_err(|e| ApiError::Malformed(e.to_string()))?;
            let time = chrono::Utc::now().timestamp().to_string();
            let signature = crypto::sign_request(&self.0.credentials.secret, "CONNECT", &info.path, &time, b"");
            (info, vec![("ts", time), ("sig", signature)])
        };
        let host = Url::parse(&self.0.base).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_default();
        let query = Serializer::new(String::new()).extend_pairs(query).finish();
        Ok(BrowserStream { url: format!("https://{host}:{}{}?{query}", info.port, info.path), cert_hash: info.cert_hash })
    }
}
