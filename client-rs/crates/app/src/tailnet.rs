//! Tailscale for this app: the system's when it has one, a node of our own
//! otherwise.

use std::{collections::HashMap, net::{IpAddr, SocketAddr}, path::PathBuf, sync::{Arc, Mutex}, time::{Duration, Instant}};

use futures_util::future::{BoxFuture, FutureExt};
use sha2::{Digest, Sha256};
use tokio::{runtime::Handle, task::AbortHandle};
use url::Url;
use usbridge_core::{connection::{DEFAULT_PORT, host_name, is_tailnet_host, split_host_port}, gamestream::Ports, route::Router};
use usbridge_tailnet::{Forward, Node, NodeConfig, NodeError, NodeState, system_is_on_tailnet};

use crate::app::lock;

const SIGN_IN_POLL: Duration = Duration::from_secs(2);
const READY_POLL: Duration = Duration::from_secs(5);
/// Between attempts to bring a node that stopped up again.
const RETRY: Duration = Duration::from_secs(1);
const RETRY_AT_MOST: Duration = Duration::from_secs(10);
const LOOPBACK: &str = "127.0.0.1";
const RTSP_PORT: u16 = 48010;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Off,
    /// The system's own Tailscale is up, and ours is not needed.
    System,
    Starting,
    /// The node stopped, and a new one is on its way.
    Reconnecting,
    SignIn(Url),
    Ready,
    Failed(String),
}

#[derive(Default)]
struct State {
    /// Counts switches on and off, so work from an earlier one cannot
    /// change what came after it.
    generation: u64,
    status: Status,
    node: Option<Node>,
    task: Option<AbortHandle>,
    forwards: HashMap<SocketAddr, Forward>,
}

/// How to get to a machine.
enum Path {
    /// The system does it.
    Direct,
    Through(Node, IpAddr),
}

/// Where a machine's streamer answers, for as long as this is kept.
pub struct Streamer {
    pub host: String,
    pub ports: Ports,
    _forwards: Vec<Forward>,
}

pub struct Tailnet {
    folder: PathBuf,
    runtime: Handle,
    state: Mutex<State>,
}

/// Empty is Tailscale itself; a bare host gets `https://`.
pub fn control_url(text: &str) -> Result<Option<Url>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let text = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let url = Url::parse(&text).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host());
    url.map(Some).ok_or("Enter the server's address, like https://headscale.example.com")
}

impl Tailnet {
    pub fn new(folder: PathBuf, runtime: Handle) -> Self {
        Self { folder, runtime, state: Mutex::default() }
    }

    pub fn status(&self) -> Status {
        lock(&self.state).status.clone()
    }

    /// One identity per control server, so switching back finds the sign-in.
    fn key_file(&self, control: Option<&Url>) -> PathBuf {
        let suffix = control.map(|url| format!("-{}", hex::encode(&Sha256::digest(url.as_str().to_lowercase())[..4])));
        self.folder.join(format!("tailscale{}.json", suffix.unwrap_or_default()))
    }

    /// Whether starting asks nothing of the user: the system is on a tailnet,
    /// or someone signed in here before.
    pub fn can_start_quietly(&self, control: Option<&Url>) -> bool {
        system_is_on_tailnet() || self.key_file(control).exists()
    }

    /// Brings the tailnet up in the background, telling `changed` each new status.
    pub fn turn_on(self: &Arc<Self>, control: Option<Url>, changed: impl Fn(Status) + Send + Sync + 'static) {
        let generation = self.reset();
        let config = NodeConfig { key_file: self.key_file(control.as_ref()), control_url: control, hostname: "usbridge-client".into(), auth_key: None, app: "usbridge-client", lasting: false };
        let this = self.clone();
        let task = self.runtime.spawn(async move {
            let set = |status: Status| {
                let mut state = lock(&this.state);
                if state.generation == generation && state.status != status {
                    state.status = status.clone();
                    drop(state);
                    changed(status);
                }
            };
            if system_is_on_tailnet() {
                return set(Status::System);
            }
            set(Status::Starting);
            // tailscale-rs ends its node for good after a few seconds without
            // a network. A phone cuts it off whenever another app is in
            // front, the browser of a sign-in among them.
            let mut wait = RETRY;
            loop {
                let lived = Instant::now();
                let Err(error) = this.run(&config, generation, &set).await else { return };
                tracing::warn!(target: "tailnet", %error, "Tailscale stopped");
                if !error.is_temporary() {
                    return set(Status::Failed(error.to_string()));
                }
                if !this.drop_node(generation).await {
                    return;
                }
                set(Status::Reconnecting);
                wait = if lived.elapsed() > RETRY_AT_MOST { RETRY } else { (wait * 2).min(RETRY_AT_MOST) };
                tokio::time::sleep(wait).await;
            }
        });
        let mut state = lock(&self.state);
        if state.generation == generation {
            state.task = Some(task.abort_handle());
        }
    }

    async fn run(&self, config: &NodeConfig, generation: u64, set: &(impl Fn(Status) + Sync)) -> Result<(), NodeError> {
        let node = Node::start(config).await?;
        {
            let mut state = lock(&self.state);
            if state.generation != generation {
                return Ok(());
            }
            state.node = Some(node.clone());
        }
        loop {
            // Goes on after signing in, as a sign-in can expire.
            let wait = match node.state().await? {
                NodeState::SignIn(url) => {
                    set(Status::SignIn(url));
                    SIGN_IN_POLL
                }
                NodeState::Ready => {
                    set(Status::Ready);
                    READY_POLL
                }
            };
            tokio::time::sleep(wait).await;
        }
    }

    /// Clears away a node that stopped. Returns whether it was still wanted.
    async fn drop_node(&self, generation: u64) -> bool {
        let node = {
            let mut state = lock(&self.state);
            if state.generation != generation {
                return false;
            }
            // They lead through the old node.
            state.forwards.clear();
            state.node.take()
        };
        if let Some(node) = node {
            // One whose parts are gone may never answer.
            let _ = tokio::time::timeout(RETRY_AT_MOST, node.stop()).await;
        }
        true
    }

    /// Forgets the running node and starts a new generation.
    fn reset(&self) -> u64 {
        let mut state = lock(&self.state);
        if let Some(task) = state.task.take() {
            task.abort();
        }
        if let Some(node) = state.node.take() {
            self.runtime.spawn(async move { node.stop().await });
        }
        state.forwards.clear();
        state.status = Status::Off;
        state.generation += 1;
        state.generation
    }

    /// Leaves the tailnet; the sign-in is kept.
    pub fn turn_off(&self) {
        self.reset();
    }

    /// `None` when the machine is on a tailnet this app is not on.
    async fn path(&self, host: &str) -> Option<Path> {
        if !is_tailnet_host(host) {
            return Some(Path::Direct);
        }
        let node = {
            let state = lock(&self.state);
            state.node.clone().filter(|_| state.status == Status::Ready)
        };
        let Some(node) = node else { return system_is_on_tailnet().then_some(Path::Direct) };
        let ip = node.resolve(host_name(host)).await.ok()??;
        Some(Path::Through(node, ip))
    }

    /// The way to the streamer on `host`, whose port is the agent's.
    pub async fn streamer(&self, host: &str, ports: Ports) -> Option<Streamer> {
        match self.path(host).await? {
            Path::Direct => Some(Streamer { host: host_name(host).to_owned(), ports, _forwards: Vec::new() }),
            Path::Through(node, ip) => {
                let http = Forward::tcp(node.clone(), SocketAddr::new(ip, ports.http)).await.ok()?;
                let https = Forward::tcp(node, SocketAddr::new(ip, ports.https)).await.ok()?;
                let ports = Ports { http: http.port(), https: https.port() };
                Some(Streamer { host: LOOPBACK.into(), ports, _forwards: vec![http, https] })
            }
        }
    }

    /// The way to a launched session: its address, the `host:port` of its
    /// handshake, and what to keep while it runs.
    pub async fn session(&self, host: &str, rtsp: &str) -> Option<(String, String, Option<Forward>)> {
        match self.path(host).await? {
            Path::Direct => Some((host_name(host).to_owned(), rtsp.to_owned(), None)),
            Path::Through(node, ip) => {
                let port = split_host_port(rtsp).1.unwrap_or(RTSP_PORT);
                let forward = Forward::stream(node, SocketAddr::new(ip, port)).await.ok()?;
                Some((LOOPBACK.into(), format!("{LOOPBACK}:{}", forward.port()), Some(forward)))
            }
        }
    }

    async fn reach(&self, host: &str) -> Option<String> {
        let Path::Through(node, ip) = self.path(host).await? else { return Some(host.to_owned()) };
        let remote = SocketAddr::new(ip, split_host_port(host).1.unwrap_or(DEFAULT_PORT));
        let local = |forward: &Forward| format!("127.0.0.1:{}", forward.port());
        if let Some(forward) = lock(&self.state).forwards.get(&remote) {
            return Some(local(forward));
        }
        let forward = Forward::tcp(node, remote).await.ok()?;
        Some(local(lock(&self.state).forwards.entry(remote).or_insert(forward)))
    }
}

impl Router for Tailnet {
    fn route<'a>(&'a self, host: &'a str) -> BoxFuture<'a, Option<String>> {
        self.reach(host).boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_urls() {
        assert_eq!(control_url("  "), Ok(None));
        assert_eq!(control_url("head.example.com").unwrap().unwrap().as_str(), "https://head.example.com/");
        assert!(control_url("ftp://x").is_err() && control_url("https://").is_err());
    }

    #[test]
    fn each_control_server_has_its_own_identity() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tailnet = Tailnet::new(dir.path().into(), runtime.handle().clone());
        let own = control_url("head.example.com").unwrap();
        assert_ne!(tailnet.key_file(None), tailnet.key_file(own.as_ref()));
        assert_eq!(tailnet.can_start_quietly(None), system_is_on_tailnet());
    }

    #[tokio::test]
    async fn only_tailnet_addresses_need_the_tailnet() {
        let tailnet = Tailnet::new(PathBuf::new(), Handle::current());
        assert_eq!(tailnet.route("192.168.1.5:81").await.as_deref(), Some("192.168.1.5:81"));
        let streamer = tailnet.streamer("192.168.1.5:81", Ports::default()).await.unwrap();
        assert_eq!((streamer.host.as_str(), streamer.ports), ("192.168.1.5", Ports::default()));
        let (address, rtsp, forward) = tailnet.session("192.168.1.5:81", "192.168.1.5:48010").await.unwrap();
        assert_eq!((address.as_str(), rtsp.as_str(), forward.is_none()), ("192.168.1.5", "192.168.1.5:48010", true));
        let direct = system_is_on_tailnet().then(|| "100.64.0.9".to_owned());
        assert_eq!(tailnet.route("100.64.0.9").await, direct);
    }
}
