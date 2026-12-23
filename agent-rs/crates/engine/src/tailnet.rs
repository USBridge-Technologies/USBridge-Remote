//! This computer in the owner's tailnet, without Tailscale being installed:
//! clients reach the API and the streamer there on the same ports.

use std::{net::Ipv4Addr, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};

use sha2::{Digest, Sha256};
use tokio::{sync::Notify, time::{Instant, sleep, timeout}};
use url::Url;
use usbridge_agent_admin::types::{Peer as Shown, Tailscale};
use usbridge_tailnet::{Host, Inbound, Me, Node, NodeConfig, NodeError, NodeState, adopt};

use crate::{Engine, api, config::Config, engine::{EngineError, lock}, serve::{self, Peer}};

const NAME: &str = "usbridge-agent";
/// How soon a sign-in shows.
const SIGN_IN_POLL: Duration = Duration::from_secs(2);
/// A sign-in may end, though that is rare.
const POLL: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_secs(5);
const RETRY_AT_MOST: Duration = Duration::from_secs(60);
/// Somebody waits for the page to sign in at.
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default, PartialEq)]
enum State {
    #[default]
    Off,
    Starting,
    SignIn(String),
    Ready(Me),
    Trouble(String),
}

#[derive(Default)]
struct Inner {
    state: State,
    node: Option<Node>,
    /// From a client, for the next start only: it is not to be kept.
    key: Option<String>,
    name: Option<String>,
    /// Counts the reasons to start anew.
    restarts: u64,
}

#[derive(Default)]
pub struct Tailnet {
    inner: Mutex<Inner>,
    wake: Notify,
    changed: Notify,
}

/// With another one of these, it is another machine.
#[derive(PartialEq)]
struct Identity {
    on: bool,
    control: String,
    restarts: u64,
}

#[derive(PartialEq)]
pub struct Ports {
    pub http: u16,
    pub https: Option<u16>,
    /// The first one of the streamer.
    pub stream: u16,
    /// Where clients send USB devices.
    pub usb: u16,
}

impl Ports {
    pub fn of(config: &Config) -> Self {
        Self { http: config.http_port, https: config.https().then_some(config.tls_port), stream: config.sunshine_port.saturating_sub(1), usb: config.usb_passthrough_port }
    }
}

impl Tailnet {
    #[cfg(test)]
    pub fn be_ready_for_tests(&self) {
        self.set(State::Ready(Me { name: "pc.tail1.ts.net".into(), host: "pc".into(), address: Ipv4Addr::new(100, 64, 0, 9) }));
    }

    /// The settings have changed.
    pub fn look_again(&self) {
        self.wake.notify_one();
    }

    pub fn me(&self) -> Option<Me> {
        match &lock(&self.inner).state {
            State::Ready(me) => Some(me.clone()),
            _ => None,
        }
    }

    /// In the words of the Go agent, which clients know.
    pub fn shown(&self) -> Tailscale {
        let with = |backend: &str| Tailscale { backend: backend.into(), ..Tailscale::default() };
        match &lock(&self.inner).state {
            State::Off => with("Stopped"),
            State::Starting => with("Starting"),
            State::SignIn(url) => Tailscale { auth_url: url.clone(), ..with("NeedsLogin") },
            State::Ready(me) => Tailscale { running: true, logged_in: true, me: Shown { host_name: me.host.clone(), dns_name: me.name.clone(), ip4: me.address.to_string(), online: true, ..Shown::default() }, ..with("Running") },
            State::Trouble(why) => with(why),
        }
    }

    fn set(&self, state: State) {
        let mut inner = lock(&self.inner);
        if inner.state != state {
            // Not the state itself: it may hold the page to sign in at.
            tracing::info!(target: "tailnet", state = match &state {
                State::Off => "off",
                State::Starting => "starting",
                State::SignIn(_) => "somebody has to sign in",
                State::Ready(_) => "ready",
                State::Trouble(why) => why,
            });
            inner.state = state;
            drop(inner);
            self.changed.notify_waiters();
        }
    }

    fn identity(&self, config: &Config) -> Identity {
        Identity { on: config.tailscale_enabled, control: config.tailscale_control_url.clone(), restarts: lock(&self.inner).restarts }
    }

    fn start_anew(&self, change: impl FnOnce(&mut Inner)) {
        let mut inner = lock(&self.inner);
        change(&mut inner);
        inner.restarts += 1;
        inner.state = State::Starting;
        drop(inner);
        self.look_again();
    }

    /// Until it is in, or somebody has to do something for that.
    async fn settled(&self) -> Result<String, EngineError> {
        let wait = async {
            loop {
                let changed = self.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                match &lock(&self.inner).state {
                    State::Ready(_) => return Ok(String::new()),
                    State::SignIn(url) => return Ok(url.clone()),
                    State::Off => return Err(EngineError::Invalid("Tailscale is off in the settings")),
                    State::Starting | State::Trouble(_) => {}
                }
                changed.await;
            }
        };
        timeout(PATIENCE, wait).await.unwrap_or(Err(EngineError::Invalid("Tailscale does not answer: is this computer connected to the internet?")))
    }
}

/// `https://` may be left out. Empty is Tailscale's own server.
fn control_server(text: &str) -> Result<String, EngineError> {
    const WRONG: EngineError = EngineError::Invalid("enter the server's address, like https://headscale.example.com");
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    let url = Url::parse(&if text.contains("://") { text.to_owned() } else { format!("https://{text}") }).map_err(|_| WRONG)?;
    let host = url.host_str().filter(|h| !h.is_empty() && matches!(url.scheme(), "http" | "https")).ok_or(WRONG)?;
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    Ok(format!("{}://{host}{port}{}", url.scheme(), url.path()).trim_end_matches('/').to_owned())
}

/// One identity for every server, for the way back not to need a sign-in: our
/// file, and the folder of the Go agent.
fn identity_files(state: &Path, control: &str) -> (PathBuf, PathBuf) {
    let suffix = if control.is_empty() { String::new() } else { format!("-own-{}", hex::encode(&Sha256::digest(control.to_lowercase())[..4])) };
    (state.join(format!("tailscale{suffix}.json")), state.join(format!("tailscale{suffix}")))
}

impl Engine {
    pub fn tailnet_address(&self) -> Option<Ipv4Addr> {
        self.tailnet.me().map(|me| me.address)
    }

    pub fn set_control_server(&self, url: &str) -> Result<Config, EngineError> {
        let url = control_server(url)?;
        let config = self.change(|c| c.tailscale_control_url = url)?;
        self.tailnet.look_again();
        Ok(config)
    }

    /// Gives the page to sign in at, or nothing if there is no need.
    pub async fn sign_in_to_tailnet(&self) -> Result<String, EngineError> {
        self.tailnet.settled().await
    }

    /// Asked for by a client. A key makes it a new machine, or the same one
    /// signed in again.
    pub async fn join_tailnet(&self, key: &str, name: &str) -> Result<(), EngineError> {
        let (key, name) = (key.trim(), name.trim());
        if !key.is_empty() {
            self.tailnet.start_anew(|inner| {
                inner.key = Some(key.to_owned());
                inner.name = (!name.is_empty()).then(|| name.to_owned());
            });
        }
        self.tailnet.settled().await.map(drop)
    }

    pub async fn sign_out_of_tailnet(&self) -> Result<(), EngineError> {
        let config = self.config();
        let node = lock(&self.tailnet.inner).node.take();
        if let Some(node) = node {
            node.stop().await;
        }
        let (ours, go) = identity_files(&config.state_dir, &config.tailscale_control_url);
        for file in [ours, go.join("tailscaled.state")] {
            match std::fs::remove_file(file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        self.tailnet.start_anew(|_| {});
        Ok(())
    }

    pub(crate) async fn look_after_tailnet(self: Arc<Self>) {
        let mut wait = RETRY;
        loop {
            let config = self.config();
            let identity = self.tailnet.identity(&config);
            if !identity.on {
                self.tailnet.set(State::Off);
                self.tailnet.wake.notified().await;
                continue;
            }
            let started = Instant::now();
            let done = self.be_on_tailnet(&config, &identity).await;
            self.leave_tailnet().await;
            let Err(error) = done else { continue };
            tracing::warn!(target: "tailnet", %error, "Tailscale stopped");
            self.tailnet.set(State::Trouble(error.to_string()));
            wait = if started.elapsed() > RETRY_AT_MOST { RETRY } else { (wait * 2).min(RETRY_AT_MOST) };
            tokio::select! {
                () = sleep(wait) => {}
                () = self.tailnet.wake.notified() => {}
            }
        }
    }

    pub(crate) async fn leave_tailnet(&self) {
        let node = lock(&self.tailnet.inner).node.take();
        if let Some(node) = node {
            node.stop().await;
        }
    }

    /// Until it is to be another machine.
    async fn be_on_tailnet(self: &Arc<Self>, config: &Config, identity: &Identity) -> Result<(), NodeError> {
        self.tailnet.set(State::Starting);
        let (key_file, go) = identity_files(&config.state_dir, &identity.control);
        match adopt(&go, &key_file) {
            Ok(true) => tracing::info!(target: "tailnet", "goes on as the machine the Go agent was"),
            Ok(false) => {}
            Err(error) => tracing::warn!(target: "tailnet", %error, "cannot go on as the machine the Go agent was"),
        }
        let (auth_key, name) = {
            let mut inner = lock(&self.tailnet.inner);
            (inner.key.take(), inner.name.clone())
        };
        let node = Node::start(&NodeConfig { key_file, control_url: identity.control.parse().ok(), hostname: name.unwrap_or_else(|| NAME.into()), auth_key, app: NAME, lasting: true }).await?;
        lock(&self.tailnet.inner).node = Some(node.clone());
        let mut open: Option<(Ports, Inbound<Node>)> = None;
        loop {
            let config = self.config();
            if self.tailnet.identity(&config) != *identity {
                return Ok(());
            }
            let wait = match node.state().await? {
                NodeState::SignIn(url) => {
                    open = None;
                    self.tailnet.set(State::SignIn(url.into()));
                    SIGN_IN_POLL
                }
                NodeState::Ready => {
                    let ports = Ports::of(&config);
                    if open.as_ref().is_none_or(|(now, _)| *now != ports) {
                        // The old ones have to be free first.
                        drop(open.take());
                        let inbound = self.let_in(node.clone(), &ports).await;
                        if let Err(error) = self.let_usb_in(&inbound, &node, ports.usb).await {
                            tracing::error!(target: "tailnet", port = ports.usb, %error, "the tailnet does not reach this port");
                        }
                        open = Some((ports, inbound));
                    }
                    self.tailnet.set(State::Ready(node.me().await?));
                    POLL
                }
            };
            tokio::select! {
                () = sleep(wait) => {}
                () = self.tailnet.wake.notified() => {}
            }
        }
    }

    /// The broker may be at another port here than clients know.
    async fn let_usb_in(self: &Arc<Self>, inbound: &Inbound<Node>, node: &Node, port: u16) -> std::io::Result<()> {
        let (engine, node) = (Arc::downgrade(self), node.clone());
        inbound.serve_with(port, move |mut far, from| {
            let (engine, node) = (engine.clone(), node.clone());
            async move {
                let Some(port) = engine.upgrade().map(|e| {
                    e.usb.bridge.remember(node, from.ip());
                    e.usb.port(&e.config())
                }) else {
                    return Ok(());
                };
                let mut near = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
                tokio::io::copy_bidirectional(&mut far, &mut near).await.map(drop)
            }
        }).await
    }

    /// Opens the API and the streamer to those `host` admits.
    pub(crate) async fn let_in<H: Host>(self: &Arc<Self>, host: H, ports: &Ports) -> Inbound<H> {
        let inbound = Inbound::new(host);
        let router = api::router(self.clone());
        let api = async |port, tls: Option<tokio_rustls::TlsAcceptor>| {
            let router = router.clone();
            let serve = move |stream, from: std::net::SocketAddr| {
                let taken = serve::take(stream, router.clone(), Peer(from.ip().to_canonical()), tls.clone());
                async move {
                    taken.await;
                    Ok(())
                }
            };
            (port, inbound.serve_with(port, serve).await)
        };
        let stream = ports.stream;
        let mut opened = vec![api(ports.http, None).await];
        if let Some(port) = ports.https {
            opened.push(api(port, Some(self.certificates.acceptor())).await);
        }
        opened.push((stream, inbound.tcp(stream, stream).await));
        opened.push((stream - 5, inbound.tcp(stream - 5, stream - 5).await));
        opened.push((stream + 10, inbound.udp(stream + 10).await));
        opened.push((stream + 21, inbound.rtsp(stream + 21).await));
        for (port, result) in opened {
            if let Err(error) = result {
                tracing::error!(target: "tailnet", port, %error, "the tailnet does not reach this port");
            }
        }
        inbound
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::engine;

    #[test]
    fn a_control_server_is_an_address() {
        let same = |text: &str| control_server(text).unwrap();
        assert_eq!(same("  "), "");
        assert_eq!(same("headscale.example.com/"), "https://headscale.example.com");
        assert_eq!(same("http://10.0.0.2:8085/hs/"), "http://10.0.0.2:8085/hs");
        assert!(control_server("ftp://example.com").is_err() && control_server("https://").is_err());
    }

    #[test]
    fn every_server_has_its_own_identity() {
        let state = Path::new("state");
        assert_eq!(identity_files(state, ""), (state.join("tailscale.json"), state.join("tailscale")));
        let (ours, go) = identity_files(state, "https://Headscale.example.com");
        assert_eq!(ours, go.with_extension("json"));
        assert_eq!(go, identity_files(state, "https://headscale.example.com").1);
    }

    #[tokio::test]
    async fn the_link_has_the_name_in_the_tailnet() {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine(folder.path());
        assert!(!engine.tailnet.shown().logged_in);
        assert!(engine.sign_in_to_tailnet().await.is_err(), "it is off");
        engine.tailnet.set(State::SignIn("https://login.tailscale.com/a/1".into()));
        assert_eq!(engine.sign_in_to_tailnet().await.unwrap(), "https://login.tailscale.com/a/1");

        engine.tailnet.be_ready_for_tests();
        assert_eq!(engine.sign_in_to_tailnet().await.unwrap(), "");
        assert_eq!(engine.tailnet.shown().me.ip4, "100.64.0.9");
        if crate::net::lan_address().is_some() {
            assert!(engine.pairing_link().contains("tailscale_host=pc.tail1.ts.net"));
        }
        engine.set_control_server("hs.example.com").unwrap();
        assert_eq!(engine.config().tailscale_control_url, "https://hs.example.com");

        let old = folder.path().join("state").join(identity_files(Path::new(""), "https://hs.example.com").0);
        std::fs::write(&old, "{}").unwrap();
        engine.sign_out_of_tailnet().await.unwrap();
        assert!(!old.exists() && engine.tailnet.me().is_none());
    }
}
