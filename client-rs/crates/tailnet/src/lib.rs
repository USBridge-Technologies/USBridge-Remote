//! Reaches tailnet addresses without a system-wide Tailscale: a node inside
//! the app, and loopback ports that forward through it, for code that can
//! only use the system's sockets (the HTTP client, moonlight-common-c).

mod forward;
mod inbound;
#[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios"))]
mod node;
mod rtsp;
mod system;

use std::{future::Future, io, net::SocketAddr};

use tokio::io::{AsyncRead, AsyncWrite};

pub use forward::Forward;
pub use inbound::{Door, Host, Inbound, KNOWN, Letters};
#[cfg(any(windows, target_os = "linux", target_os = "macos", target_os = "android", target_os = "ios"))]
pub use node::{Me, Node, NodeConfig, NodeError, NodeState, Peer, adopt};
pub use system::{system_is_on_tailnet, system_login};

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
}
