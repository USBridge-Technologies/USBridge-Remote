use std::{
    collections::HashMap,
    fs,
    hash::{BuildHasher, RandomState},
    io::{self, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, atomic::{AtomicU16, Ordering}},
    time::Duration,
};

use base64::{Engine, prelude::BASE64_STANDARD};
use tailscale::{AuthState, Config, Device, netstack};
use url::Url;

use crate::{Datagrams, Door, Host, Letters, Network};

const EPHEMERAL: RangeInclusive<u16> = 49152..=65535;
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
/// Longer than a dial over a poor network takes.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    #[error("Tailscale rejected the key.")]
    KeyRejected,
    #[error("The Tailscale identity file is unusable: {0}")]
    Identity(String),
    #[error("Tailscale: {0}")]
    Other(tailscale::Error),
    #[error("Tailscale does not answer")]
    Silent,
}

impl NodeError {
    /// Whether a new node may do better with the same settings.
    pub fn is_temporary(&self) -> bool {
        matches!(self, Self::Other(_) | Self::Silent)
    }
}

impl From<tailscale::Error> for NodeError {
    fn from(error: tailscale::Error) -> Self {
        match error {
            tailscale::Error::AuthKeyRejected => Self::KeyRejected,
            tailscale::Error::KeyFileRead | tailscale::Error::KeyFileWrite => Self::Identity(error.to_string()),
            _ => Self::Other(error),
        }
    }
}

pub struct NodeConfig {
    /// Holds this node's identity. One file per control server, so switching
    /// back finds the earlier sign-in.
    pub key_file: PathBuf,
    /// A Headscale server; Tailscale's own when empty.
    pub control_url: Option<Url>,
    pub hostname: String,
    pub auth_key: Option<String>,
    /// What the machine list says it runs.
    pub app: &'static str,
    /// Whether it stays in the machine list while it is off.
    pub lasting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeState {
    /// Someone has to open this page and sign in.
    SignIn(Url),
    Ready,
}

/// This app as a machine on the tailnet.
#[derive(Clone)]
pub struct Node {
    device: Device,
    key_file: Arc<PathBuf>,
}

impl Node {
    pub async fn start(config: &NodeConfig) -> Result<Self, NodeError> {
        let mut device_config = Config::default_with_key_file(&config.key_file).await?;
        if let Some(url) = config.control_url.clone() {
            device_config.control_server_url = url;
        }
        device_config.requested_hostname = Some(config.hostname.clone());
        device_config.client_name = Some(config.app.into());
        device_config.ephemeral = !config.lasting;
        let device = Device::new(&device_config, config.auth_key.clone()).await?;
        Ok(Self { device, key_file: Arc::new(config.key_file.clone()) })
    }

    /// Waits for the control server to answer.
    pub async fn state(&self) -> Result<NodeState, NodeError> {
        let answer = tokio::time::timeout(ANSWER_TIMEOUT, self.device.is_authorized()).await.map_err(|_| NodeError::Silent)?;
        Ok(match answer? {
            AuthState::Authorized => NodeState::Ready,
            AuthState::NotAuthorized(url) => NodeState::SignIn(url),
        })
    }

    /// The tailnet address of `host`: an address as it is, or a peer's name.
    pub async fn resolve(&self, host: &str) -> Result<Option<IpAddr>, NodeError> {
        if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
            return Ok(Some(ip));
        }
        Ok(self.device.peer_by_name(host).await?.map(|peer| peer.tailnet_address.ipv4.addr().into()))
    }

    /// Who has this address.
    pub async fn peer(&self, address: IpAddr) -> Result<Option<Peer>, NodeError> {
        Ok(self.device.peer_by_tailnet_ip(address).await?.map(|node| Peer { host: node.hostname, tags: node.tags }))
    }

    /// Known once it is signed in.
    pub async fn me(&self) -> Result<Me, NodeError> {
        let node = tokio::time::timeout(ANSWER_TIMEOUT, self.device.self_node()).await.map_err(|_| NodeError::Silent)??;
        Ok(Me { name: node.fqdn(false), host: node.hostname.clone(), address: node.tailnet_address.ipv4.addr() })
    }

    /// The email address it is signed in with, known once it is signed in.
    pub async fn login(&self) -> Result<Option<String>, NodeError> {
        let node = tokio::time::timeout(ANSWER_TIMEOUT, self.device.self_node()).await.map_err(|_| NodeError::Silent)??;
        Ok(ts_runtime::login_of(&node.node_key))
    }

    pub async fn stop(&self) {
        self.device.force_shutdown(Some(STOP_TIMEOUT)).await;
    }

    /// Stops and forgets the identity. The control server drops an ephemeral
    /// node once it is offline; a lasting one stays in the list.
    pub async fn sign_out(&self) -> io::Result<()> {
        self.stop().await;
        fs::remove_file(&*self.key_file)
    }
}

/// This machine as others see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// With the name of the tailnet.
    pub name: String,
    pub host: String,
    pub address: Ipv4Addr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub host: String,
    pub tags: Vec<String>,
}

/// Goes on as the machine that Tailscale's Go library has been, from the
/// folder it kept its state in: same name, same address, and nobody has to
/// sign in again. Tells if it could.
pub fn adopt(folder: &Path, key_file: &Path) -> io::Result<bool> {
    if key_file.exists() {
        return Ok(false);
    }
    let text = match fs::read(folder.join("tailscaled.state")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        text => text?,
    };
    let Some((machine, node)) = go_keys(&text) else { return Ok(false) };
    let mut keys = tailscale::keys::PersistState::default();
    let bad = |_| io::Error::from(io::ErrorKind::InvalidData);
    keys.machine_key = machine.parse().map_err(bad)?;
    keys.node_key = node.parse().map_err(bad)?;
    write_private(key_file, &serde_json::to_vec(&serde_json::json!({ "key_state": keys }))?)?;
    Ok(true)
}

fn go_keys(state: &[u8]) -> Option<(String, String)> {
    let state: HashMap<String, String> = serde_json::from_slice(state).ok()?;
    let value = |key: &str| BASE64_STANDARD.decode(state.get(key)?).ok();
    let profile = String::from_utf8(value("_current-profile")?).ok()?;
    let settings: serde_json::Value = serde_json::from_slice(&value(&profile)?).ok()?;
    let node = settings["Config"]["PrivateNodeKey"].as_str().filter(|k| k.trim_start_matches("privkey:").contains(|c| c != '0'))?;
    Some((String::from_utf8(value("_machinekey")?).ok()?, node.to_owned()))
}

fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content)
}

/// tailscale-rs does not pick a free port itself. Counting up from a random
/// start neither repeats a port in use here nor one from the last run, whose
/// late packets could still arrive.
fn next_port() -> u16 {
    static NEXT: LazyLock<AtomicU16> = LazyLock::new(|| AtomicU16::new(RandomState::new().hash_one(0) as u16));
    EPHEMERAL.start() + NEXT.fetch_add(1, Ordering::Relaxed) % EPHEMERAL.len() as u16
}

fn io_error(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::other(error)
}

pub struct Socket {
    socket: netstack::UdpSocket,
    remote: SocketAddr,
}

impl Network for Node {
    type Tcp = netstack::TcpStream;
    type Udp = Socket;

    async fn tcp(&self, remote: SocketAddr) -> io::Result<Self::Tcp> {
        self.device.tcp_connect(remote).await.map_err(io_error)
    }

    async fn udp(&self, remote: SocketAddr) -> io::Result<Socket> {
        let ip: Ipv4Addr = self.device.ipv4_addr().await.map_err(io_error)?;
        let socket = self.device.udp_bind((ip, next_port()).into()).await.map_err(io_error)?;
        Ok(Socket { socket, remote })
    }
}

impl Host for Node {
    type Door = netstack::TcpListener;
    type Udp = netstack::UdpSocket;

    async fn listen(&self, port: u16) -> io::Result<Self::Door> {
        let ip = self.device.ipv4_addr().await.map_err(io_error)?;
        self.device.tcp_listen((ip, port).into()).await.map_err(io_error)
    }

    async fn bind(&self, port: u16) -> io::Result<Self::Udp> {
        let ip = self.device.ipv4_addr().await.map_err(io_error)?;
        self.device.udp_bind((ip, port).into()).await.map_err(io_error)
    }
}

impl Door for netstack::TcpListener {
    type Stream = netstack::TcpStream;

    async fn accept(&self) -> io::Result<(Self::Stream, SocketAddr)> {
        let stream = netstack::TcpListener::accept(self).await.map_err(io_error)?;
        let from = stream.remote_addr();
        Ok((stream, from))
    }
}

impl Letters for netstack::UdpSocket {
    async fn send_to(&self, data: &[u8], to: SocketAddr) -> io::Result<()> {
        netstack::UdpSocket::send_to(self, to, data).await.map_err(io_error)
    }

    async fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        netstack::UdpSocket::recv_from(self, buffer).await.map(|(from, n)| (n, from)).map_err(io_error)
    }
}

impl Datagrams for Socket {
    async fn send(&self, data: &[u8]) -> io::Result<()> {
        self.socket.send_to(self.remote, data).await.map_err(io_error)
    }

    async fn recv(&self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let (from, n) = self.socket.recv_from(buffer).await.map_err(io_error)?;
            if from == self.remote {
                return Ok(n);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[tokio::test]
    async fn goes_on_as_the_machine_go_was() {
        let folder = tempfile::tempdir().unwrap();
        let key_file = folder.path().join("keys.json");
        assert!(!adopt(folder.path(), &key_file).unwrap());

        let key = |digit: &str| format!("privkey:{}", digit.repeat(64));
        let state = |node: &str| {
            let text = |t: String| BASE64_STANDARD.encode(t);
            serde_json::json!({
                "_machinekey": text(key("a")),
                "_current-profile": text("profile-1f2e".into()),
                "profile-1f2e": text(serde_json::json!({ "ControlURL": "https://controlplane.tailscale.com", "Config": { "PrivateNodeKey": node } }).to_string()),
            })
            .to_string()
        };
        let file = folder.path().join("tailscaled.state");
        // It was never signed in.
        fs::write(&file, state(&key("0"))).unwrap();
        assert!(!adopt(folder.path(), &key_file).unwrap());
        fs::write(&file, state(&key("b"))).unwrap();
        assert!(adopt(folder.path(), &key_file).unwrap());
        assert!(!adopt(folder.path(), &key_file).unwrap(), "only once");

        let keys = Config::default_with_key_file(&key_file).await.unwrap().key_state;
        assert_eq!((keys.machine_key.to_string(), keys.node_key.to_string()), (key("a"), key("b")));
    }

    #[test]
    fn ports_are_ephemeral_and_do_not_repeat() {
        let ports: HashSet<u16> = (0..5000).map(|_| next_port()).collect();
        assert_eq!(ports.len(), 5000);
        assert!(ports.iter().all(|p| EPHEMERAL.contains(p)));
    }
}
