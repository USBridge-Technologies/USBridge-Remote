//! Reaches tailnet addresses without a system-wide Tailscale: a node inside
//! the app, and loopback ports that forward through it, for code that can
//! only use the system's sockets (the HTTP client, moonlight-common-c).

mod forward;
mod inbound;
#[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios"))]
mod node;
mod rtsp;

use std::{future::Future, io, net::{Ipv4Addr, SocketAddr, UdpSocket}};

use tokio::io::{AsyncRead, AsyncWrite};

pub use forward::Forward;
pub use inbound::{Door, Host, Inbound, Letters};
#[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios"))]
pub use node::{Me, Node, NodeConfig, NodeError, NodeState, Peer, adopt};

/// Where forwarded traffic goes.
pub trait Network: Clone + Send + Sync + 'static {
    type Tcp: AsyncRead + AsyncWrite + Send + 'static;
    type Udp: Datagrams;

    fn tcp(&self, remote: SocketAddr) -> impl Future<Output = io::Result<Self::Tcp>> + Send;
    fn udp(&self, remote: SocketAddr) -> impl Future<Output = io::Result<Self::Udp>> + Send;
}

/// A datagram socket with one peer.
pub trait Datagrams: Send + Sync + 'static {
    fn send(&self, data: &[u8]) -> impl Future<Output = io::Result<()>> + Send;
    fn recv(&self, buffer: &mut [u8]) -> impl Future<Output = io::Result<usize>> + Send;
}

/// Whether the system itself is on a tailnet. Tailnet addresses then work
/// like any other, and the app's node is not needed.
pub fn system_is_on_tailnet() -> bool {
    // Connecting a UDP socket sends nothing; it asks the system for a route.
    let source = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|s| {
        s.connect((Ipv4Addr::new(100, 100, 100, 100), 53))?;
        s.local_addr()
    });
    matches!(source, Ok(SocketAddr::V4(a)) if is_tailnet(*a.ip()))
}

/// 100.64.0.0/10.
fn is_tailnet(ip: Ipv4Addr) -> bool {
    ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64
}

#[cfg(test)]
pub(crate) mod testing {
    use tokio::net::{TcpStream, UdpSocket};

    use super::*;

    /// The system's own network, standing in for a tailnet.
    #[derive(Clone)]
    pub struct System;

    impl Network for System {
        type Tcp = TcpStream;
        type Udp = UdpSocket;

        async fn tcp(&self, remote: SocketAddr) -> io::Result<TcpStream> {
            TcpStream::connect(remote).await
        }
        async fn udp(&self, remote: SocketAddr) -> io::Result<UdpSocket> {
            let socket = UdpSocket::bind("127.0.0.1:0").await?;
            socket.connect(remote).await?;
            Ok(socket)
        }
    }

    impl Datagrams for UdpSocket {
        async fn send(&self, data: &[u8]) -> io::Result<()> {
            UdpSocket::send(self, data).await.map(drop)
        }
        async fn recv(&self, buffer: &mut [u8]) -> io::Result<usize> {
            UdpSocket::recv(self, buffer).await
        }
    }

    #[test]
    fn tailnet_range() {
        let on = |a, b| is_tailnet(Ipv4Addr::new(a, b, 0, 1));
        assert!(on(100, 64) && on(100, 127));
        assert!(!on(100, 63) && !on(100, 128) && !on(10, 64));
    }
}
