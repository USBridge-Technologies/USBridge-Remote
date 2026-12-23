use std::{io, net::{Ipv4Addr, SocketAddr}, sync::{Arc, Mutex, PoisonError}, time::Duration};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::{io::copy_bidirectional, net::{TcpListener, UdpSocket}, task::JoinSet, time::timeout};

use crate::{Datagrams, Network, rtsp};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// A keyframe arrives as one burst of hundreds of packets.
const UDP_BUFFER: usize = 4 << 20;
/// The largest UDP payload.
const MAX_DATAGRAM: usize = 65_535;
const RETRY: Duration = Duration::from_millis(200);

/// Loopback ports that lead to a tailnet address. Dropping it closes them
/// and every connection made through them.
pub struct Forward {
    port: u16,
    _tasks: JoinSet<()>,
}

pub(crate) async fn connect<N: Network>(network: &N, remote: SocketAddr) -> io::Result<N::Tcp> {
    timeout(CONNECT_TIMEOUT, network.tcp(remote)).await.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

impl Forward {
    /// Forwards TCP connections as they are.
    pub async fn tcp<N: Network>(network: N, remote: SocketAddr) -> io::Result<Self> {
        Self::serve(move |mut local| {
            let network = network.clone();
            async move {
                let mut remote = Box::pin(connect(&network, remote).await?);
                copy_bidirectional(&mut local, &mut remote).await.map(drop)
            }
        })
        .await
    }

    /// Forwards a GameStream session: the RTSP handshake at `remote`, and the
    /// UDP streams it names, whose ports it rewrites to loopback ones.
    pub async fn stream<N: Network>(network: N, remote: SocketAddr) -> io::Result<Self> {
        let session = Arc::new(rtsp::Session::new(network, remote));
        Self::serve(move |local| {
            let session = session.clone();
            async move { session.relay(local).await }
        })
        .await
    }

    async fn serve<F>(handle: impl Fn(tokio::net::TcpStream) -> F + Send + 'static) -> io::Result<Self>
    where
        F: Future<Output = io::Result<()>> + Send + 'static,
    {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                let Ok((local, _)) = listener.accept().await else {
                    tokio::time::sleep(RETRY).await;
                    continue;
                };
                while connections.try_join_next().is_some() {}
                let relayed = handle(local);
                connections.spawn(async move {
                    if let Err(error) = relayed.await {
                        tracing::debug!(target: "tailnet", %error, "a forwarded connection ended");
                    }
                });
            }
        });
        Ok(Self { port, _tasks: tasks })
    }

    /// The loopback port to connect to.
    pub fn port(&self) -> u16 {
        self.port
    }
}

pub(crate) fn local_udp() -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // The system may cap these; a smaller buffer still works.
    let _ = socket.set_recv_buffer_size(UDP_BUFFER);
    let _ = socket.set_send_buffer_size(UDP_BUFFER);
    socket.set_nonblocking(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, 0)).into())?;
    UdpSocket::from_std(socket.into())
}

/// Forwards datagrams both ways between a loopback port and `remote`, until
/// `tasks` is dropped. Answers go to whoever wrote last. Returns the port.
pub(crate) async fn udp<N: Network>(network: &N, remote: SocketAddr, tasks: &mut JoinSet<()>) -> io::Result<u16> {
    let far = Arc::new(network.udp(remote).await?);
    let near = Arc::new(local_udp()?);
    let port = near.local_addr()?.port();
    let client = Arc::new(Mutex::new(None::<SocketAddr>));

    tasks.spawn({
        let (near, far, client) = (near.clone(), far.clone(), client.clone());
        async move {
            let mut buffer = vec![0; MAX_DATAGRAM];
            loop {
                // Windows reports an unreachable peer here; the socket is fine.
                let Ok((n, from)) = near.recv_from(&mut buffer).await else {
                    tokio::time::sleep(RETRY).await;
                    continue;
                };
                *client.lock().unwrap_or_else(PoisonError::into_inner) = Some(from);
                if let Err(error) = far.send(&buffer[..n]).await {
                    tracing::debug!(target: "tailnet", %error, "a datagram was not sent");
                }
            }
        }
    });
    tasks.spawn(async move {
        let mut buffer = vec![0; MAX_DATAGRAM];
        loop {
            let Ok(n) = far.recv(&mut buffer).await else {
                tokio::time::sleep(RETRY).await;
                continue;
            };
            let to = *client.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(to) = to {
                let _ = near.send_to(&buffer[..n], to).await;
            }
        }
    });
    Ok(port)
}

#[cfg(test)]
mod tests {
    use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpStream};

    use super::*;
    use crate::testing::System;

    #[tokio::test]
    async fn tcp_reaches_the_remote_and_closes_on_drop() {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forward = Forward::tcp(System, server.local_addr().unwrap()).await.unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut text = [0; 4];
            socket.read_exact(&mut text).await.unwrap();
            socket.write_all(&text).await.unwrap();
            std::future::pending::<()>().await;
        });
        let port = forward.port();
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client.write_all(b"ping").await.unwrap();
        let mut text = [0; 4];
        client.read_exact(&mut text).await.unwrap();
        assert_eq!(&text, b"ping");

        drop(forward);
        let closed = timeout(Duration::from_secs(5), client.read(&mut text)).await.expect("the connection ends");
        assert!(matches!(closed, Ok(0) | Err(_)));
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    }

    #[tokio::test]
    async fn udp_answers_go_to_the_last_writer() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut tasks = JoinSet::new();
        let port = udp(&System, server.local_addr().unwrap(), &mut tasks).await.unwrap();
        let mut buffer = [0; 2000];
        for round in 0..2u8 {
            let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            client.send_to(&[round; 1392], ("127.0.0.1", port)).await.unwrap();
            let (n, from) = server.recv_from(&mut buffer).await.unwrap();
            server.send_to(&buffer[..n], from).await.unwrap();
            let n = timeout(Duration::from_secs(5), client.recv(&mut buffer)).await.expect("an answer").unwrap();
            assert_eq!(buffer[..n], [round; 1392]);
        }
    }
}
