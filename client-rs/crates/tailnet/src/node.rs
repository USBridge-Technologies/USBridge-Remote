use std::{
    fs,
    hash::{BuildHasher, RandomState},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    ops::RangeInclusive,
    path::PathBuf,
    sync::{Arc, LazyLock, atomic::{AtomicU16, Ordering}},
    time::Duration,
};

use tailscale::{AuthState, Config, Device, netstack};
use url::Url;

use crate::{Datagrams, Network};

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
        device_config.client_name = Some("usbridge-client".into());
        // Gone from the machine list when the app closes, not left "offline".
        device_config.ephemeral = true;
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

    pub async fn stop(&self) {
        self.device.force_shutdown(Some(STOP_TIMEOUT)).await;
    }

    /// Stops and forgets the identity. The node is ephemeral, so the control
    /// server drops it once it is offline.
    pub async fn sign_out(&self) -> io::Result<()> {
        self.stop().await;
        fs::remove_file(&*self.key_file)
    }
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

    #[test]
    fn ports_are_ephemeral_and_do_not_repeat() {
        let ports: HashSet<u16> = (0..5000).map(|_| next_port()).collect();
        assert_eq!(ports.len(), 5000);
        assert!(ports.iter().all(|p| EPHEMERAL.contains(p)));
    }
}
