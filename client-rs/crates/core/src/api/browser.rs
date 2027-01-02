//! Where a browser finds the picture of the USBridge Streamer. The agent
//! passes the question on, and signs for those who have no key of their own.

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use url::{Url, form_urlencoded::Serializer};

use super::{AgentClient, ApiError};
use crate::{crypto, http::{Answer, fetch}};

const INFO: &str = "/webtransport/info";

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

impl AgentClient {
    /// `Unsupported` when the machine runs another streamer.
    pub async fn browser_stream(&self) -> Result<BrowserStream, ApiError> {
        let (info, query) = if self.0.credentials.token_id.is_some() {
            let Grant { info, ts, sig, role, share } = self.post("/api/guest/wt-grant", &serde_json::json!({})).await?;
            (info, vec![("ts", ts), ("sig", sig), ("role", role), ("share", share)])
        } else {
            // Signed as it is: the streamer knows no numbers made up for a request.
            let request = self.0.http.get(format!("{}{INFO}", self.0.base)).timeout(super::TIMEOUT);
            let request = self.signature(&Method::GET, INFO, b"").into_iter().fold(request, |request, (name, value)| request.header(name, value));
            let Answer { status, body } = fetch(request).await?;
            match status {
                StatusCode::OK => {}
                StatusCode::UNAUTHORIZED => return Err(ApiError::Unauthorized),
                StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE | StatusCode::BAD_GATEWAY => return Err(ApiError::Unsupported),
                status => return Err(ApiError::Refused { status: status.as_u16(), message: format!("The streamer answered HTTP {}.", status.as_u16()) }),
            }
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
