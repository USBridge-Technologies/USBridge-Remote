//! HTTP client for the account backend: login, licenses, encrypted vault.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{crypto::Sealed, http::{self, fetch}};

const TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(any(target_arch = "wasm32", test))]
/// The server itself waits 10 seconds for the machine.
const RELAY_TIMEOUT: Duration = Duration::from_secs(15);
const BACKEND: &str = "https://usbridge-entitlement.fatkulinamir80.workers.dev";

#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("not signed in, or the session has expired")]
    Unauthorized,
    #[error("the account has no synced data yet")]
    NotFound,
    /// Another device wrote first. Carries its record when there is one.
    #[error("another device synced first")]
    Conflict(Option<Record>),
    /// There was something, and it is over.
    #[error("this has ended")]
    Gone,
    #[error("too many attempts, try again later")]
    TooOften,
    #[error("{0}")]
    Rejected(String),
    #[error("the account service cannot be reached: {0}")]
    Network(#[from] reqwest::Error),
}

/// Why an offer did not get to a distant machine, or was not taken there.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RelayError {
    /// The person there has not answered yet.
    #[error("Waiting for the person at the computer.")]
    Pending,
    #[error("The person at the computer declined the connection.")]
    Denied,
    #[error("This access has ended.")]
    Ended,
    #[error("The machine cannot be reached directly, and connecting through the USBridge server needs Pro on it.")]
    NeedsPro,
    #[error("The machine is not connected to the internet, or does not take connections from outside now.")]
    NotThere,
    #[error("Too many attempts. Try again later.")]
    TooOften,
    #[error("The USBridge server cannot be reached: {0}")]
    Unreachable(String),
    #[error("The machine refused the connection: {0}")]
    Other(String),
}

/// The vault as the backend stores it.
#[derive(Debug, Clone, Deserialize)]
pub struct Record {
    pub ciphertext: String,
    pub nonce: String,
    pub version: i64,
}

impl Record {
    pub fn sealed(&self) -> Sealed {
        Sealed { ciphertext: self.ciphertext.clone(), nonce: self.nonce.clone() }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoginStart {
    pub code: String,
    pub verification_url: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoginPoll {
    pub status: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub account_token: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Refreshed {
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub account_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct License {
    /// `desktop` or `sbc`.
    pub kind: String,
    pub identifier: String,
    /// `licensed`, `trial`, `trial_used`, `revoked`.
    pub status: String,
    pub tier: String,
}

/// An invitation, as everyone with its link may see it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Share {
    pub device_name: String,
    pub role: String,
    pub require_consent: bool,
    /// Whom it was sent to, mostly hidden.
    pub email_hint: String,
    pub live: bool,
}

/// Lets a guest in, together with the key it was made for.
#[derive(Clone, Deserialize)]
pub struct Ticket {
    pub ticket: String,
    #[serde(default)]
    pub expires_in: u64,
    #[serde(default)]
    pub hw_id: String,
    #[serde(default)]
    pub device_name: String,
}

/// Named as Go's `runtime.GOOS` and `GOARCH`, as the Go client and the
/// backend name them.
fn device_info() -> Value {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        "x86" => "386",
        "arm" => "arm",
        other => other,
    };
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    json!({"os": os, "arch": arch, "cores": cores})
}

#[derive(Clone)]
pub struct Cloud {
    http: reqwest::Client,
    base: String,
}

impl Default for Cloud {
    fn default() -> Self {
        Self::new(BACKEND)
    }
}

impl Cloud {
    pub fn new(base: &str) -> Self {
        let http = http::far();
        Self { http, base: base.trim_end_matches('/').to_owned() }
    }

    async fn call<T: DeserializeOwned>(&self, method: Method, path: &str, token: Option<&str>, body: Option<Value>) -> Result<T, CloudError> {
        let mut request = self.http.request(method, format!("{}{path}", self.base)).timeout(TIMEOUT);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        // The URL can hold a login code, so it stays out of error text.
        let response = fetch(request).await.map_err(reqwest::Error::without_url)?;
        match response.status {
            StatusCode::OK => serde_json::from_slice(&response.body).map_err(|e| CloudError::Rejected(format!("the account service sent an answer this client cannot read: {e}"))),
            StatusCode::UNAUTHORIZED => Err(CloudError::Unauthorized),
            status => {
                let body: Value = serde_json::from_slice(&response.body).unwrap_or_default();
                Err(match status {
                    StatusCode::NOT_FOUND => CloudError::NotFound,
                    StatusCode::GONE => CloudError::Gone,
                    StatusCode::TOO_MANY_REQUESTS => CloudError::TooOften,
                    StatusCode::CONFLICT if body["message"].is_null() => {
                        CloudError::Conflict(serde_json::from_value(body["current"].clone()).ok())
                    }
                    _ => {
                        let text = body["message"].as_str().or(body["error"].as_str()).unwrap_or("request failed");
                        CloudError::Rejected(format!("{text} (HTTP {})", status.as_u16()))
                    }
                })
            }
        }
    }

    pub async fn login_start(&self) -> Result<LoginStart, CloudError> {
        let device = json!({"device_info": device_info()});
        self.call(Method::POST, "/v1/account/login/start", None, Some(device)).await
    }

    pub async fn login_poll(&self, code: &str) -> Result<LoginPoll, CloudError> {
        let query: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("code", code).finish();
        self.call(Method::GET, &format!("/v1/account/login/poll?{query}"), None, None).await
    }

    pub async fn refresh(&self, token: &str) -> Result<Refreshed, CloudError> {
        self.call(Method::POST, "/v1/account/token/refresh", Some(token), None).await
    }

    pub async fn share(&self, id: &str) -> Result<Share, CloudError> {
        self.call(Method::GET, &format!("/v1/shares/{id}/public"), None, None).await
    }

    pub async fn ticket(&self, token: &str, id: &str, public_key: &str) -> Result<Ticket, CloudError> {
        self.call(Method::POST, &format!("/v1/shares/{id}/ticket"), Some(token), Some(json!({"guest_pubkey": public_key}))).await
    }

    /// Hands a browser's offer to a machine that only the server reaches, and
    /// takes its answer back. The machine knows by `signature` whose it is.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) async fn relay_offer(&self, signature: Vec<(&'static str, String)>, body: Value) -> Result<String, RelayError> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Said {
            sdp: String,
            error: String,
        }
        let request = self.http.post(format!("{}/v1/webrtc/signal-relay/offer", self.base)).timeout(RELAY_TIMEOUT).json(&body);
        let request = signature.into_iter().fold(request, |request, (name, value)| request.header(name, value));
        let answer = fetch(request).await.map_err(|e| RelayError::Unreachable(e.without_url().to_string()))?;
        let Said { sdp, error } = serde_json::from_slice(&answer.body).unwrap_or_default();
        if answer.status.is_success() && !sdp.is_empty() {
            return Ok(sdp);
        }
        Err(match error.as_str() {
            _ if answer.status == StatusCode::TOO_MANY_REQUESTS => RelayError::TooOften,
            "consent_pending" => RelayError::Pending,
            "consent_denied" => RelayError::Denied,
            "share_ended" => RelayError::Ended,
            "not_pro" => RelayError::NeedsPro,
            "agent_unreachable" | "timeout" => RelayError::NotThere,
            _ => RelayError::Other(if error.is_empty() { format!("HTTP {}", answer.status.as_u16()) } else { error }),
        })
    }

    pub async fn licenses(&self, token: &str) -> Result<Vec<License>, CloudError> {
        #[derive(Deserialize)]
        struct Licenses {
            #[serde(default)]
            licenses: Vec<License>,
        }
        Ok(self.call::<Licenses>(Method::GET, "/manage/api/licenses", Some(token), None).await?.licenses)
    }

    pub async fn delete_account(&self, token: &str) -> Result<(), CloudError> {
        self.call::<serde::de::IgnoredAny>(Method::DELETE, "/v1/account", Some(token), None).await.map(drop)
    }

    pub async fn vault_version(&self, token: &str) -> Result<i64, CloudError> {
        #[derive(Deserialize)]
        struct Meta {
            version: i64,
        }
        Ok(self.call::<Meta>(Method::GET, "/v1/sync/connections/meta", Some(token), None).await?.version)
    }

    pub async fn vault(&self, token: &str) -> Result<Record, CloudError> {
        self.call(Method::GET, "/v1/sync/connections", Some(token), None).await
    }

    /// Stores the vault if the server still has `expected_version`.
    pub async fn store_vault(&self, token: &str, sealed: &Sealed, expected_version: i64) -> Result<i64, CloudError> {
        #[derive(Deserialize)]
        struct Stored {
            version: i64,
        }
        let body = json!({"ciphertext": sealed.ciphertext, "nonce": sealed.nonce, "expected_version": expected_version});
        Ok(self.call::<Stored>(Method::PUT, "/v1/sync/connections", Some(token), Some(body)).await?.version)
    }
}
