//! Guests by e-mail. The USBridge server sends the invitation and signs what
//! the guest shows here; who may do what is decided on this computer. Such
//! guests come over a network of their own, where they see nothing else.

use std::{collections::{HashMap, HashSet}, fs, io, net::{IpAddr, SocketAddr}, sync::{Arc, Mutex, Weak}, time::Duration};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use chrono::Utc;
use rand::RngCore;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{sync::Notify, time::{Instant, timeout}};
use usbridge_agent_admin::types::{Policy, Share};
use usbridge_tailnet::{Host, Inbound, Node, NodeConfig, NodeState};

use crate::{Engine, access::AccessError, engine::lock, files, hwid, net, tailnet::Ports};

const LOOK: Duration = Duration::from_secs(15);
const RETRY: Duration = Duration::from_secs(30);
const COMES_UP: Duration = Duration::from_secs(45);
const ANSWER: Duration = Duration::from_secs(15);
const FLUSH: Duration = Duration::from_secs(120);
/// How long an answer about a machine counts: it is asked for every datagram.
const ADMITTED: Duration = Duration::from_secs(5);
const REFUSED: Duration = Duration::from_secs(2);
const LONGEST: i64 = 366 * 24 * 3600;

#[derive(Debug, thiserror::Error)]
pub enum InviteError {
    #[error(transparent)]
    Access(#[from] AccessError),
    #[error("too many invitations: try again later")]
    TooMany,
    #[error("the USBridge server does not take the invitation: {0}")]
    Cloud(String),
    #[error("the network for guests does not come up: {0}")]
    Network(String),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Invitation {
    pub email: String,
    pub role: String,
    /// Seconds from now; 0 is for ever.
    pub expires_in: i64,
    pub require_consent: Option<bool>,
    pub policy: Option<Policy>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sent {
    pub invite_url: String,
    pub mail_sent: bool,
}

/// What the server knows of an invitation.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Remote {
    pub id: String,
    pub status: String,
    pub accepted_at: i64,
    pub last_seen: i64,
}

struct Joined {
    node: Node,
    address: String,
    _inbound: Inbound<GuestHost>,
}

#[derive(Default)]
struct Network {
    joined: Option<Joined>,
    /// The guests whose server entry has the present address.
    told: HashSet<String>,
    not_before: Option<Instant>,
}

#[derive(Default)]
pub struct Invitations {
    registered: Mutex<bool>,
    network: tokio::sync::Mutex<Network>,
    /// Ended here, which the server is still to learn.
    ended: Mutex<Vec<String>>,
    wake: Notify,
}

/// Only machines of guests get anywhere.
#[derive(Clone)]
struct GuestHost {
    node: Node,
    engine: Weak<Engine>,
    known: Arc<Mutex<HashMap<IpAddr, (bool, Instant)>>>,
}

impl Host for GuestHost {
    type Door = <Node as Host>::Door;
    type Udp = <Node as Host>::Udp;

    async fn listen(&self, port: u16) -> io::Result<Self::Door> {
        self.node.listen(port).await
    }

    async fn bind(&self, port: u16) -> io::Result<Self::Udp> {
        self.node.bind(port).await
    }

    async fn admits(&self, from: SocketAddr) -> bool {
        let now = Instant::now();
        if let Some((admitted, until)) = lock(&self.known).get(&from.ip())
            && now < *until
        {
            return *admitted;
        }
        let peer = timeout(REFUSED, self.node.peer(from.ip())).await.ok().and_then(Result::ok).flatten();
        let admitted = match (peer, self.engine.upgrade()) {
            (Some(peer), Some(engine)) => peer.tags.iter().any(|t| t == "tag:guest") && engine.access.list().iter().any(|s| is_invited(s) && machine_name(&s.id) == peer.host),
            _ => false,
        };
        let mut known = lock(&self.known);
        known.retain(|_, (_, until)| now < *until);
        known.insert(from.ip(), (admitted, now + if admitted { ADMITTED } else { REFUSED }));
        admitted
    }
}

fn is_invited(share: &Share) -> bool {
    !share.local && share.live(Utc::now().timestamp())
}

/// What the server calls the machine of a guest.
fn machine_name(id: &str) -> String {
    format!("g-{}", id.to_lowercase().chars().filter(char::is_ascii_alphanumeric).take(20).collect::<String>())
}

/// The server knows three roles only; it takes the smallest that is enough.
fn role_for_server(share: &Share) -> &str {
    let caps = share.rights().caps;
    match share.role.as_str() {
        "custom" if Policy::viewer().caps.contains(caps) => "viewer",
        "custom" if Policy::operator().caps.contains(caps) => "operator",
        "custom" => "technician",
        role => role,
    }
}

fn message(method: &Method, path: &str, time: &str, body: &[u8]) -> String {
    format!("{method}\n{path}\n{time}\n{}", hex::encode(Sha256::digest(body)))
}

impl Engine {
    /// How the server knows this computer again. Kept, as the server takes
    /// the first key it sees.
    fn device_key(&self) -> io::Result<Ed25519KeyPair> {
        let path = self.config().state_dir.join("guest_device.key");
        let read = |text: &str| BASE64_STANDARD.decode(text.trim()).ok().and_then(|seed| Ed25519KeyPair::from_seed_unchecked(&seed).ok());
        match fs::read_to_string(&path) {
            Ok(text) if let Some(key) = read(&text) => return Ok(key),
            // Not to be written over because of a passing trouble.
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut seed = [0; 32];
        rand::thread_rng().fill_bytes(&mut seed);
        files::replace(&path, BASE64_STANDARD.encode(seed).as_bytes())?;
        Ed25519KeyPair::from_seed_unchecked(&seed).map_err(io::Error::other)
    }

    async fn ask_server<T: DeserializeOwned + Default>(&self, method: Method, path: &str, body: Option<Value>) -> Result<T, InviteError> {
        let cloud = |why: &dyn std::fmt::Display| InviteError::Cloud(why.to_string());
        let body = body.map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let time = Utc::now().timestamp().to_string();
        let signature = self.device_key().map_err(|e| cloud(&e))?.sign(message(&method, path, &time, &body).as_bytes());
        let request = self.cloud.http.request(method, format!("{}{path}", self.cloud.sources.backend)).timeout(ANSWER);
        let request = request.header("Content-Type", "application/json").header("X-Device-Id", hwid::get()).header("X-Device-Ts", time).header("X-Device-Sig", BASE64_STANDARD.encode(signature));
        let answer = request.body(body).send().await.map_err(|e| cloud(&e.without_url()))?;
        let status = answer.status();
        let text = answer.bytes().await.map_err(|e| cloud(&e.without_url()))?;
        if status.is_success() {
            return if text.is_empty() { Ok(T::default()) } else { serde_json::from_slice(&text).map_err(|_| cloud(&"an unclear answer")) };
        }
        let why: Value = serde_json::from_slice(&text).unwrap_or_default();
        Err(match (status, why["error"].as_str()) {
            (StatusCode::PAYMENT_REQUIRED, Some("free_limit")) => AccessError::Full.into(),
            (StatusCode::TOO_MANY_REQUESTS, _) => InviteError::TooMany,
            (_, why) => cloud(&why.map_or_else(|| status.to_string(), |w| w.chars().take(200).collect())),
        })
    }

    /// Asked by the owner. Nothing is left of an invitation that did not work.
    pub async fn invite(self: &Arc<Self>, wanted: Invitation) -> Result<(Share, Sent), InviteError> {
        if !(0..=LONGEST).contains(&wanted.expires_in) {
            return Err(AccessError::BadShare("an access lasts for a year at most").into());
        }
        let network = if self.config().guest_own_tailscale { "tailscale" } else { "usbridge" };
        let share = self.access.invite(&wanted.email, &wanted.role, wanted.policy, wanted.expires_in, wanted.require_consent.unwrap_or(true), network, self.paid())?;
        match self.send(&share).await {
            Ok(sent) => {
                self.access.note("created", &share.id, &format!("{} {}", share.email, share.role));
                Ok((share, sent))
            }
            Err(error) => {
                self.access.forget(&share.id)?;
                self.tell_ended(&share.id);
                Err(error)
            }
        }
    }

    async fn send(self: &Arc<Self>, share: &Share) -> Result<Sent, InviteError> {
        if !*lock(&self.invitations.registered) {
            let key = self.device_key().map_err(|e| InviteError::Cloud(e.to_string()))?;
            let _: Value = self.ask_server(Method::POST, "/v1/device/key", Some(json!({ "hw_id": hwid::get(), "pubkey": BASE64_STANDARD.encode(key.public_key()) }))).await?;
            *lock(&self.invitations.registered) = true;
        }
        let mut form = json!({ "id": share.id, "guest_email": share.email, "role": role_for_server(share), "require_consent": share.require_consent, "device_name": net::host_name(), "network": share.network });
        if share.expires_at != 0 {
            form["share_exp"] = share.expires_at.into();
        }
        let sent = self.ask_server(Method::POST, "/v1/device/shares", Some(form)).await?;
        let mut network = self.invitations.network.lock().await;
        let address = self.guest_address(&mut network).await?;
        self.tell_address(&share.id, &address).await.map_err(|e| InviteError::Network(e.to_string()))?;
        network.told.insert(share.id.clone());
        Ok(sent)
    }

    async fn tell_address(&self, id: &str, address: &str) -> Result<(), InviteError> {
        self.ask_server::<Value>(Method::POST, &format!("/v1/device/shares/{id}/host"), Some(json!({ "host": address }))).await.map(drop)
    }

    /// Where invited guests find this computer; joins their network if needed.
    async fn guest_address(self: &Arc<Self>, network: &mut Network) -> Result<String, InviteError> {
        let failed = |why: &dyn std::fmt::Display| InviteError::Network(why.to_string());
        let config = self.config();
        if config.guest_own_tailscale {
            return self.tailnet_address().map(|a| a.to_string()).ok_or(failed(&"sign in to Tailscale first"));
        }
        if let Some(joined) = &network.joined {
            return Ok(joined.address.clone());
        }
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Key {
            control_url: String,
            auth_key: String,
            hostname: String,
        }
        let key: Key = self.ask_server(Method::POST, "/v1/device/tailnet-key", Some(json!({}))).await?;
        let control_url = key.control_url.parse().map_err(|_| failed(&"the server gave no address for it"))?;
        // The key is for a new machine every time.
        let key_file = config.state_dir.join("tailscale-guest.json");
        let _ = fs::remove_file(&key_file);
        let form = NodeConfig { key_file, control_url: Some(control_url), hostname: key.hostname, auth_key: Some(key.auth_key), app: "usbridge-agent", lasting: false };
        let node = Node::start(&form).await.map_err(|e| failed(&e))?;
        let host = GuestHost { node: node.clone(), engine: Arc::downgrade(self), known: Arc::default() };
        let comes = timeout(COMES_UP, async {
            match node.state().await? {
                NodeState::Ready => node.me().await.map(Some),
                NodeState::SignIn(_) => Ok(None),
            }
        });
        let address = match comes.await {
            Ok(Ok(Some(me))) => me.address.to_string(),
            other => {
                node.stop().await;
                return Err(match other {
                    Ok(Ok(_)) => failed(&"the server's key does not count"),
                    Ok(Err(error)) => failed(&error),
                    Err(_) => failed(&"it takes too long"),
                });
            }
        };
        let inbound = self.let_in(host, &Ports { https: None, ..Ports::of(&config) }).await;
        tracing::info!(target: "invite", "guests can come over their network");
        network.joined = Some(Joined { node, address: address.clone(), _inbound: inbound });
        network.told.clear();
        Ok(address)
    }

    /// The access is over here at once; the server learns of it when it can.
    pub(crate) fn tell_ended(&self, id: &str) {
        lock(&self.invitations.ended).push(id.to_owned());
        self.invitations.wake.notify_one();
    }

    pub(crate) async fn invited(&self) -> HashMap<String, Remote> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct List {
            shares: Vec<Remote>,
        }
        if self.access.list().iter().all(|s| s.local) {
            return HashMap::new();
        }
        let list = timeout(Duration::from_secs(3), self.ask_server::<List>(Method::GET, "/v1/device/shares", None)).await;
        list.ok().and_then(Result::ok).unwrap_or_default().shares.into_iter().map(|r| (r.id.clone(), r)).collect()
    }

    pub(crate) async fn look_after_invitations(self: Arc<Self>) {
        let mut flushed = Instant::now();
        loop {
            self.keep_guest_network().await;
            let ended = std::mem::take(&mut *lock(&self.invitations.ended));
            for id in ended {
                match self.ask_server::<Value>(Method::DELETE, &format!("/v1/device/shares/{id}"), None).await {
                    Ok(_) => {}
                    // The guest is refused here in any case.
                    Err(error) => tracing::info!(target: "invite", %error, "the server still lists an access that is over"),
                }
            }
            if flushed.elapsed() >= FLUSH {
                flushed = Instant::now();
                self.send_log().await;
            }
            tokio::select! {
                () = tokio::time::sleep(LOOK) => {}
                () = self.invitations.wake.notified() => {}
            }
        }
    }

    /// The paid plans show the owner on the web who came.
    async fn send_log(&self) {
        let events = self.access.unsent();
        if !self.paid() || events.is_empty() {
            return;
        }
        if self.ask_server::<Value>(Method::POST, "/v1/device/shares/audit", Some(json!({ "events": events }))).await.is_err() {
            self.access.not_sent(events);
        }
    }

    async fn keep_guest_network(self: &Arc<Self>) {
        let mut network = self.invitations.network.lock().await;
        let guests: Vec<_> = self.access.list().into_iter().filter(is_invited).map(|s| s.id).collect();
        if guests.is_empty() || self.config().guest_own_tailscale {
            self.close(&mut network).await;
            if guests.is_empty() {
                return;
            }
        }
        // It ends for good after some time without the internet.
        if let Some(joined) = &network.joined
            && !matches!(joined.node.state().await, Ok(NodeState::Ready))
        {
            self.close(&mut network).await;
        }
        if network.not_before.is_some_and(|t| Instant::now() < t) {
            return;
        }
        let done = async {
            let address = self.guest_address(&mut network).await?;
            for id in guests {
                if !network.told.contains(&id) {
                    self.tell_address(&id, &address).await?;
                    network.told.insert(id);
                }
            }
            Ok::<_, InviteError>(())
        };
        let done = done.await;
        network.not_before = done.is_err().then(|| Instant::now() + RETRY);
        if let Err(error) = done {
            tracing::warn!(target: "invite", %error, "invited guests cannot come now");
        }
    }

    async fn close(&self, network: &mut Network) {
        if let Some(joined) = network.joined.take() {
            joined.node.stop().await;
            network.told.clear();
            tracing::info!(target: "invite", "the network for guests is closed");
        }
    }

    pub(crate) async fn leave_guest_network(&self) {
        // Somebody may be joining it just now; the server forgets such a node.
        if let Ok(mut network) = timeout(REFUSED, self.invitations.network.lock()).await {
            self.close(&mut network).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{Json, Router, body::Bytes, extract::State, http::{HeaderMap, Uri}, routing::any};
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};

    use usbridge_agent_admin::types::Caps;

    use super::*;
    use crate::{cloud::Sources, config::Config, engine::Desk, streamer::kind::Places};

    #[test]
    fn a_guest_is_known_by_the_machine() {
        assert_eq!(machine_name("aB3_x-9"), "g-ab3x9");
        assert_eq!(machine_name(&"Z".repeat(30)), format!("g-{}", "z".repeat(20)));
    }

    #[test]
    fn the_server_gets_the_smallest_role_that_is_enough() {
        let role = |caps| role_for_server(&Share { role: "custom".into(), policy: Some(Policy { caps, ..Default::default() }), ..Default::default() }).to_owned();
        assert_eq!((role(Caps::VIEW), role(Caps::VIEW | Caps::INPUT), role(Caps::VIEW | Caps::USB)), ("viewer".into(), "operator".into(), "technician".into()));
        assert_eq!(role_for_server(&Share { role: "viewer".into(), ..Default::default() }), "viewer");
    }

    type Log = Arc<Mutex<Vec<(String, Value)>>>;

    /// Plays the server, which checks who asks.
    async fn server(log: Log) -> String {
        async fn answer(State((log, key)): State<(Log, Arc<Mutex<Vec<u8>>>)>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> (StatusCode, Json<Value>) {
            let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
            if uri.path() == "/v1/device/key" {
                *lock(&key) = BASE64_STANDARD.decode(asked["pubkey"].as_str().unwrap()).unwrap();
            }
            let text = message(&method, uri.path(), headers["x-device-ts"].to_str().unwrap(), &body);
            let signature = BASE64_STANDARD.decode(&headers["x-device-sig"]).unwrap();
            UnparsedPublicKey::new(&ED25519, lock(&key).clone()).verify(text.as_bytes(), &signature).unwrap();
            lock(&log).push((format!("{method} {}", uri.path()), asked));
            match uri.path() {
                "/v1/device/shares" => (StatusCode::OK, Json(json!({ "invite_url": "https://web.usbridge.io/i/1", "mail_sent": true }))),
                "/v1/device/tailnet-key" => (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "no_network_today" }))),
                _ => (StatusCode::OK, Json(json!({}))),
            }
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().fallback(any(answer)).with_state((log, Arc::default()));
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(crate::serve::connection(stream, router.clone(), None));
            }
        });
        address
    }

    #[tokio::test]
    async fn an_invitation_is_whole_or_not_there() {
        let folder = tempfile::tempdir().unwrap();
        let log = Log::default();
        let path = folder.path().join("config.yaml");
        Config { state_dir: folder.path().join("state"), tailscale_enabled: false, http_port: 0, ..Default::default() }.save(&path).unwrap();
        let engine = Engine::open_with(&path, Places::new, Sources { backend: server(log.clone()).await, ..Sources::none() }, Desk::none()).unwrap();
        let wanted = || Invitation { email: " Anna@Example.com ".into(), role: "operator".into(), expires_in: 3600, ..Default::default() };

        // The network for guests does not come up.
        let failed = engine.invite(wanted()).await;
        assert!(matches!(&failed, Err(InviteError::Cloud(why)) if why == "no_network_today"), "{failed:?}");
        assert!(engine.access.list().is_empty() && lock(&engine.invitations.ended).len() == 1);

        // The owner's own is not there either, then it is.
        engine.change(|c| c.guest_own_tailscale = true).unwrap();
        assert!(matches!(engine.invite(wanted()).await, Err(InviteError::Network(_))));
        engine.tailnet.be_ready_for_tests();
        lock(&log).clear();
        let (share, sent) = engine.invite(wanted()).await.unwrap();
        assert_eq!((share.email.as_str(), share.network.as_str(), share.require_consent, sent.mail_sent), ("anna@example.com", "tailscale", true, true));
        let asked = lock(&log).clone();
        assert_eq!((asked[0].0.as_str(), &asked[0].1["role"], &asked[0].1["id"]), ("POST /v1/device/shares", &json!("operator"), &json!(share.id)));
        assert_eq!(asked[1], (format!("POST /v1/device/shares/{}/host", share.id), json!({ "host": "100.64.0.9" })));

        assert!(matches!(engine.invite(wanted()).await, Err(InviteError::Access(AccessError::Full))));
        assert!(matches!(engine.invite(Invitation { email: "nobody".into(), ..wanted() }).await, Err(InviteError::Access(_))));

        engine.revoke_share("", &share.id).unwrap();
        assert!(lock(&engine.invitations.ended).contains(&share.id));
    }
}
