//! The agent's HTTP API, the same on the software agent and the KVM.

#[cfg(any(target_arch = "wasm32", test))]
pub mod browser;
mod beside;
mod calls;
#[cfg(not(target_arch = "wasm32"))]
mod clipboard;
mod form;
#[cfg(any(target_arch = "wasm32", test))]
pub mod tunnel;
pub mod types;
#[cfg(not(target_arch = "wasm32"))]
mod upload;
#[cfg(target_arch = "wasm32")]
#[path = "upload_web.rs"]
mod upload;

use std::{sync::{Arc, atomic::{AtomicU32, Ordering}}, time::Duration};

use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use usbridge_rt::Instant;

#[cfg(any(target_arch = "wasm32", test))]
pub use browser::BrowserStream;
#[cfg(not(target_arch = "wasm32"))]
pub use clipboard::ClipboardLine;

use crate::{connection::split_host_port, invitation::Guest, crypto, http::{self, Answer, fetch}, root_cause};

const TIMEOUT: Duration = Duration::from_secs(15);
/// A machine that is there takes the connection at once.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("The machine cannot be reached: {0}")]
    Unreachable(String),
    #[error("Access denied. The token may have changed on the machine.")]
    Unauthorized,
    /// Older agents and the KVM lack some endpoints.
    #[error("This agent does not support that.")]
    Unsupported,
    #[error("{message}")]
    Refused { status: u16, message: String },
    #[error("The agent sent an answer this client cannot read: {0}")]
    Malformed(String),
}

impl From<reqwest::Error> for ApiError {
    fn from(error: reqwest::Error) -> Self {
        let reason = if error.is_timeout() { "timed out".into() } else { root_cause(&error) };
        Self::Unreachable(reason)
    }
}

/// What a scoped token may do (`agent/internal/guestauth/caps.go`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Capability {
    Pen = 1 << 3,
    Display = 1 << 10,
    DisplayMain = 1 << 12,
    DisplayExclusive = 1 << 13,
    Disks = 1 << 9,
}

/// The access token: the machine's master key, or a scoped
/// `usbloc1.<id>.<secret>` token.
struct Credentials {
    token_id: Option<String>,
    secret: Vec<u8>,
    /// Invited by mail: has tickets in place of a secret.
    guest: Option<Arc<Guest>>,
}

impl Credentials {
    fn parse(token: &str) -> Self {
        let token = token.trim();
        let parts: Vec<_> = token.split('.').collect();
        match parts[..] {
            ["usbloc1", id, secret] if !id.is_empty() && secret.len() >= 32 => {
                Self { token_id: Some(id.to_owned()), secret: secret.into(), guest: None }
            }
            _ => Self { token_id: None, secret: token.into(), guest: None },
        }
    }
}

struct Inner {
    http: reqwest::Client,
    base: String,
    credentials: Credentials,
    capabilities: AtomicU32,
    #[cfg(any(target_arch = "wasm32", test))]
    way: std::sync::Mutex<Way>,
}

/// How requests get to the machine.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Clone, Default)]
pub enum Way {
    #[default]
    Direct,
    /// Nothing reaches it until there is a stream.
    Distant,
    Tunnel(tunnel::Tunnel),
}

/// Cheap to clone; clones share one connection pool.
#[derive(Clone)]
pub struct AgentClient(Arc<Inner>);

#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    error: String,
    #[serde(default)]
    data: Value,
}

impl AgentClient {
    /// `host` may carry a port. `token` is the machine's access token.
    pub fn new(host: &str, token: &str) -> Self {
        let (name, port) = split_host_port(host);
        let name = if name.contains(':') { format!("[{name}]") } else { name.to_owned() };
        Self::with(&name, port, Credentials::parse(token))
    }

    /// Somebody who was invited to a machine, which only the stream reaches.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn of_guest(guest: Arc<Guest>) -> Self {
        let this = Self::with("usbridge", None, Credentials { token_id: None, secret: Vec::new(), guest: Some(guest) });
        this.set_way(Way::Distant);
        this
    }

    fn with(name: &str, port: Option<u16>, credentials: Credentials) -> Self {
        // Until the agent says otherwise, a scoped token holds nothing.
        let capabilities = if credentials.token_id.is_some() || credentials.guest.is_some() { 0 } else { u32::MAX };
        let http = http::near(CONNECT_TIMEOUT).build().expect("TLS provider is installed");
        Self(Arc::new(Inner {
            http,
            base: http::base(name, port),
            credentials,
            capabilities: capabilities.into(),
            #[cfg(any(target_arch = "wasm32", test))]
            way: Default::default(),
        }))
    }

    /// By which the machine's USB broker knows its clients.
    pub fn secret(&self) -> &[u8] {
        &self.0.credentials.secret
    }

    pub fn can(&self, capability: Capability) -> bool {
        self.0.capabilities.load(Ordering::Relaxed) & capability as u32 != 0
    }

    #[cfg(any(target_arch = "wasm32", test))]
    fn way(&self) -> std::sync::MutexGuard<'_, Way> {
        self.0.way.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub fn set_way(&self, way: Way) {
        *self.way() = way;
    }

    /// Whether only the stream reaches the machine.
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn is_distant(&self) -> bool {
        !matches!(*self.way(), Way::Direct)
    }

    async fn fetch(&self, request: reqwest::RequestBuilder) -> Result<Answer, ApiError> {
        self.fetch_within(request, TIMEOUT).await
    }

    /// `_limit` is for a tunnel: other requests have theirs already.
    async fn fetch_within(&self, request: reqwest::RequestBuilder, _limit: Duration) -> Result<Answer, ApiError> {
        #[cfg(any(target_arch = "wasm32", test))]
        {
            let way = self.way().clone();
            match way {
                Way::Direct => {}
                Way::Distant => return Err(ApiError::Unreachable("there is no stream to it".into())),
                Way::Tunnel(tunnel) => {
                    return usbridge_rt::timeout(_limit, tunnel::carry(&tunnel, request)).await.unwrap_or_else(|_| Err(ApiError::Unreachable("timed out".into())));
                }
            }
        }
        Ok(fetch(request).await?)
    }

    /// The headers that say who asks.
    fn signature(&self, method: &Method, uri: &str, body: &[u8]) -> Vec<(&'static str, String)> {
        let Credentials { token_id, secret, guest } = &self.0.credentials;
        if let Some(guest) = guest {
            return guest.signature(method.as_str(), uri, body);
        }
        let mut headers = Vec::new();
        if !secret.is_empty() {
            let timestamp = chrono::Utc::now().timestamp().to_string();
            headers.push(("X-Auth-Signature", crypto::sign_request(secret, method.as_str(), uri, &timestamp, body)));
            headers.push(("X-Auth-Timestamp", timestamp));
        }
        headers.extend(token_id.clone().map(|id| ("X-Access-Token-ID", id)));
        headers
    }

    fn signed(&self, method: Method, uri: &str, body: &[u8]) -> reqwest::RequestBuilder {
        let uri = &once(uri);
        let request = self.0.http.request(method.clone(), format!("{}{uri}", self.0.base)).timeout(TIMEOUT);
        self.signature(&method, uri, body).into_iter().fold(request, |request, (name, value)| request.header(name, value))
    }

    fn request(&self, method: Method, uri: &str, body: Vec<u8>) -> reqwest::RequestBuilder {
        self.signed(method, uri, &body).header("Content-Type", "application/json").body(body)
    }

    async fn send<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T, ApiError> {
        Self::understood(self.fetch(request).await?)
    }

    fn understood<T: DeserializeOwned>(Answer { status, body }: Answer) -> Result<T, ApiError> {
        let envelope = serde_json::from_slice::<Envelope>(&body);
        match status {
            StatusCode::NOT_FOUND | StatusCode::NOT_IMPLEMENTED => return Err(ApiError::Unsupported),
            StatusCode::UNAUTHORIZED => return Err(ApiError::Unauthorized),
            _ => {}
        }
        let envelope = match envelope {
            Ok(envelope) => envelope,
            Err(error) if status.is_success() => return Err(ApiError::Malformed(error.to_string())),
            Err(_) => return Err(ApiError::Refused { status: status.as_u16(), message: format!("The agent answered HTTP {}.", status.as_u16()) }),
        };
        if !status.is_success() || !envelope.success {
            let text = [envelope.message, envelope.error].into_iter().find(|t| !t.is_empty());
            let message = text.unwrap_or_else(|| format!("The agent answered HTTP {}.", status.as_u16()));
            return Err(ApiError::Refused { status: status.as_u16(), message });
        }
        serde_json::from_value(envelope.data).map_err(|e| ApiError::Malformed(e.to_string()))
    }

    async fn get<T: DeserializeOwned>(&self, uri: &str) -> Result<T, ApiError> {
        self.send(self.request(Method::GET, uri, Vec::new())).await
    }

    async fn post<T: DeserializeOwned>(&self, uri: &str, body: &impl Serialize) -> Result<T, ApiError> {
        let body = serde_json::to_vec(body).map_err(|e| ApiError::Malformed(e.to_string()))?;
        self.send(self.request(Method::POST, uri, body)).await
    }

    /// A call whose answer carries nothing of interest.
    async fn act(&self, uri: &str, body: &impl Serialize) -> Result<(), ApiError> {
        self.post::<Value>(uri, body).await.map(drop)
    }

    async fn delete(&self, uri: &str) -> Result<(), ApiError> {
        self.send::<Value>(self.request(Method::DELETE, uri, Vec::new())).await.map(drop)
    }

    /// Round trip to the unauthenticated health check.
    pub async fn ping(&self) -> Result<Duration, ApiError> {
        let start = Instant::now();
        let request = self.0.http.get(format!("{}/api/healthz", self.0.base)).timeout(PROBE_TIMEOUT);
        let status = self.fetch(request).await?.status;
        // Older ones have no such check, but say what they are.
        let there = status.is_success() || status == StatusCode::NOT_FOUND && self.device_info().await.is_ok();
        if there { Ok(start.elapsed()) } else { Err(ApiError::Refused { status: status.as_u16(), message: "Not a USBridge agent.".into() }) }
    }
}

/// With a random number: the machine carries each signed request out only
/// once, and would take the same one twice in a second for a recording. It is
/// part of the address, so the signature has it, and older ones ignore it.
fn once(uri: &str) -> String {
    let number: [u8; 16] = rand::random();
    format!("{uri}{}_n={}", if uri.contains('?') { '&' } else { '?' }, hex::encode(number))
}

/// Query strings are signed exactly as sent, so they are built in one place.
fn with_query(path: &str, pairs: &[(&str, &str)]) -> String {
    let query: String = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish();
    format!("{path}?{query}")
}

/// One path segment, percent-encoded.
fn segment(text: &str) -> String {
    let mut url = url::Url::parse("http://x").expect("constant URL");
    url.path_segments_mut().expect("http has a path").push(text);
    url.path().trim_start_matches('/').to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use sha2::Digest;

    use super::*;
    use crate::testing::{Reply, serve};

    fn client(base: &str, token: &str) -> AgentClient {
        AgentClient::new(base.trim_start_matches("http://"), token)
    }

    #[tokio::test]
    async fn requests_are_signed_over_what_is_sent() {
        let base = serve(|r| {
            let signed = crypto::sign_request(b"key", &r.method, &r.uri, r.header("x-auth-timestamp").unwrap(), &r.body);
            Reply::json(if r.header("x-auth-signature") == Some(&signed) { 200 } else { 401 }, json!({"success": true, "data": "body"}))
        })
        .await;
        client(&base, "key").save_script("a b/ü.py", "text").await.unwrap();
        assert_eq!(client(&base, "key").script_content("a b/ü.py").await.unwrap(), "body");
        assert!(matches!(client(&base, "other").act("/api/x", &()).await, Err(ApiError::Unauthorized)));
    }

    #[tokio::test]
    async fn no_two_requests_are_the_same() {
        let seen = std::sync::Mutex::new(std::collections::HashSet::new());
        let base = serve(move |r| {
            let new = r.uri.starts_with("/api/pcpanel/button?_n=") && seen.lock().unwrap().insert(r.header("x-auth-signature").unwrap().to_owned());
            Reply::json(if new { 200 } else { 409 }, json!({"success": true}))
        })
        .await;
        let c = client(&base, "key");
        for _ in 0..5 {
            c.act("/api/pcpanel/button", &()).await.unwrap();
        }
    }

    /// Whoever listens learns nothing, and the machine knows whom it is for.
    #[tokio::test]
    async fn a_pin_travels_sealed_and_with_a_name() {
        let base = serve(|r| {
            let body: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
            let text = |name: &str| body[name].as_str().unwrap().to_owned();
            let sealed = crypto::Sealed { ciphertext: text("payload"), nonce: text("iv") };
            let told: serde_json::Value = serde_json::from_slice(&crypto::open(&crypto::derive_agent_key(b"key"), &sealed).unwrap()).unwrap();
            let fits = r.path == "/api/auth/sync" && told["moonlight_client"] == "ab12" && !String::from_utf8_lossy(&r.body).contains("1234");
            let status = if fits && told["moonlight_pin"] == "1234" { "paired" } else { "error" };
            Reply::json(200, json!({"success": true, "data": {"sunshine_status": status}}))
        })
        .await;
        client(&base, "key").submit_pin("1234", "ab12").await.unwrap();
        assert!(client(&base, "key").submit_pin("9", "ab12").await.is_err());
    }

    #[tokio::test]
    async fn an_image_is_copied_in_pieces() {
        let content: Vec<u8> = (0..600_000u32).map(|i| i as u8).collect();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), &content).unwrap();
        let wanted = content.clone();
        let base = serve(move |r| {
            // The image itself is signed by its hash.
            let hash = hex::encode(sha2::Sha256::digest(&r.body));
            let signed = crypto::sign_request(b"key", &r.method, &r.uri, r.header("x-auth-timestamp").unwrap(), b"");
            let fits = r.path == format!("/api/iso/upload?_sha256={hash}") && r.header("x-auth-signature") == Some(&signed) && r.header("x-file-size") == Some("600000");
            let whole = r.header("content-length").is_some() && r.body.windows(wanted.len()).any(|w| w == wanted);
            let named = String::from_utf8_lossy(&r.body[..300]).contains("name=\"file\"; filename=\"a b.iso\"");
            Reply::json(if fits && whole && named { 200 } else { 400 }, json!({"success": true}))
        })
        .await;
        let sent = std::sync::Arc::default();
        let opened = tokio::fs::File::open(file.path()).await.unwrap();
        client(&base, "key").upload_image("a b.iso", opened, content.len() as u64, std::sync::Arc::clone(&sent)).await.unwrap();
        assert_eq!(sent.load(std::sync::atomic::Ordering::Relaxed), 600_000);
    }

    #[tokio::test]
    async fn scoped_tokens_send_their_id_and_start_without_rights() {
        let secret = "s".repeat(32);
        let base = serve(|r| {
            assert_eq!(r.header("x-access-token-id"), Some("share1"));
            Reply::json(200, json!({"success": true, "data": {"access_caps": 1 << 10}}))
        })
        .await;
        let scoped = client(&base, &format!("usbloc1.share1.{secret}"));
        assert!(!scoped.can(Capability::Display));
        scoped.sync(&types::SyncRequest::default()).await.unwrap();
        assert!(scoped.can(Capability::Display) && !scoped.can(Capability::DisplayMain));
        assert!(client(&base, "master").can(Capability::DisplayMain));
    }

    #[tokio::test]
    async fn a_kvm_changes_its_devices_after_answering() {
        let asked = std::sync::atomic::AtomicU32::new(0);
        let base = serve(move |r| match r.path.as_str() {
            "/api/device/start" => {
                let body: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                assert!(body["merge"] == false && body["devices"][0]["device"] == "keyboard", "a bare list leaves the setup network on");
                Reply::json(202, json!({"success": true, "data": {"status": "mounting"}}))
            }
            _ => {
                let first = asked.fetch_add(1, Ordering::Relaxed) == 0;
                let devices = if first { json!([{"type": "rndis:usbsetup"}]) } else { json!([]) };
                Reply::json(200, json!({"success": true, "data": {"devices": devices, "mount_in_progress": first}}))
            }
        })
        .await;
        let kvm = client(&base, "key");
        kvm.replace_devices(&[types::DeviceStart { device: "keyboard".into(), ..Default::default() }]).await.unwrap();
        assert!(kvm.settled_devices().await.unwrap().devices.is_empty());
    }

    #[tokio::test]
    async fn failures_are_told_apart() {
        let base = serve(|r| match r.path.as_str() {
            "/missing" => Reply::text(404, "nope"),
            "/refused" => Reply::json(200, json!({"success": false, "message": "busy"})),
            "/conflict" => Reply::json(409, json!({"success": false, "error": "in use"})),
            _ => Reply::text(200, "<html>"),
        })
        .await;
        let c = client(&base, "k");
        assert!(matches!(c.get::<Value>("/missing").await, Err(ApiError::Unsupported)));
        assert_eq!(c.get::<Value>("/refused").await.unwrap_err().to_string(), "busy");
        assert_eq!(c.get::<Value>("/conflict").await.unwrap_err().to_string(), "in use");
        assert!(matches!(c.get::<Value>("/html").await, Err(ApiError::Malformed(_))));
        assert!(matches!(client("http://127.0.0.1:1", "k").ping().await, Err(ApiError::Unreachable(_))));
    }

    #[tokio::test]
    async fn a_machine_without_a_health_check_is_there_too() {
        let old = serve(|r| if r.path == "/api/device/info" { Reply::json(200, json!({"success": true, "data": {}})) } else { Reply::text(404, "") }).await;
        assert!(client(&old, "k").ping().await.is_ok());
        let other = serve(|_| Reply::text(404, "")).await;
        assert!(client(&other, "k").ping().await.is_err());
    }

    #[test]
    fn addresses_and_segments() {
        crate::init_tls();
        assert_eq!(AgentClient::new("10.0.0.1", "").0.base, "http://10.0.0.1:8080");
        assert_eq!(AgentClient::new("[::1]:81", "").0.base, "http://[::1]:81");
        assert_eq!(segment("a/b c"), "a%2Fb%20c");
    }
}
