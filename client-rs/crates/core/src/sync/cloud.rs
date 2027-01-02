//! HTTP client for the account backend: login, licenses, encrypted vault.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{crypto::Sealed, http::{self, fetch}};

const TIMEOUT: Duration = Duration::from_secs(10);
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
    #[error("{0}")]
    Rejected(String),
    #[error("the account service cannot be reached: {0}")]
    Network(#[from] reqwest::Error),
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
