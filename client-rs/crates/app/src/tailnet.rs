//! Tailscale for this app: the system's when it has one, a node of our own
//! otherwise.

use std::{collections::HashMap, net::SocketAddr, path::PathBuf, sync::{Arc, Mutex}, time::Duration};

use futures_util::future::{BoxFuture, FutureExt};
use sha2::{Digest, Sha256};
use tokio::{runtime::Handle, task::AbortHandle};
use url::Url;
use usbridge_core::{connection::{DEFAULT_PORT, is_tailnet_host, split_host_port}, route::Router};
use usbridge_tailnet::{Forward, Node, NodeConfig, NodeError, NodeState, system_is_on_tailnet};

use crate::app::lock;

const SIGN_IN_POLL: Duration = Duration::from_secs(2);
const READY_POLL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Off,
    /// The system's own Tailscale is up, and ours is not needed.
    System,
    Starting,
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
        let config = NodeConfig { key_file: self.key_file(control.as_ref()), control_url: control, hostname: "usbridge-client".into(), auth_key: None };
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
            if let Err(error) = this.run(config, generation, &set).await {
                tracing::error!(target: "tailnet", %error, "Tailscale stopped");
                set(Status::Failed(error.to_string()));
            }
        });
        let mut state = lock(&self.state);
        if state.generation == generation {
            state.task = Some(task.abort_handle());
        }
    }

    async fn run(&self, config: NodeConfig, generation: u64, set: &(impl Fn(Status) + Sync)) -> Result<(), NodeError> {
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

    async fn reach(&self, host: &str) -> Option<String> {
        if !is_tailnet_host(host) {
            return Some(host.to_owned());
        }
        let node = {
            let state = lock(&self.state);
            state.node.clone().filter(|_| state.status == Status::Ready)
        };
        let Some(node) = node else { return system_is_on_tailnet().then(|| host.to_owned()) };
        let (name, port) = split_host_port(host);
        let remote = SocketAddr::new(node.resolve(name).await.ok()??, port.unwrap_or(DEFAULT_PORT));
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
        let direct = system_is_on_tailnet().then(|| "100.64.0.9".to_owned());
        assert_eq!(tailnet.route("100.64.0.9").await, direct);
    }
}
