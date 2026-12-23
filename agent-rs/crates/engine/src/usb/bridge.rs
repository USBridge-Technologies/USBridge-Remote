//! The broker connects back to the client that has the device. Only the
//! agent is in the tailnet, so for clients there the broker asks it.

use std::{io, net::{IpAddr, Ipv4Addr, SocketAddr}, sync::{Arc, Mutex}, time::Duration};

use tokio::{io::{AsyncBufReadExt, BufReader, copy_bidirectional}, net::{TcpListener, TcpStream}, time::{sleep, timeout}};
use usbridge_tailnet::Network;

use crate::engine::lock;

const HEADER: Duration = Duration::from_secs(5);
const DIAL: Duration = Duration::from_secs(10);

/// Goes to whoever came to the broker last.
pub struct Bridge<N> {
    last: Arc<Mutex<Option<(N, IpAddr)>>>,
}

impl<N> Default for Bridge<N> {
    fn default() -> Self {
        Self { last: Arc::default() }
    }
}

impl<N: Network> Bridge<N> {
    pub fn remember(&self, through: N, who: IpAddr) {
        *lock(&self.last) = Some((through, who));
    }

    /// Works from now on, and tells where.
    pub async fn open(&self) -> io::Result<SocketAddr> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let last = Arc::downgrade(&self.last);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    sleep(Duration::from_millis(200)).await;
                    continue;
                };
                let Some(last) = last.upgrade() else { return };
                let to = lock(&last).as_ref().map(|(n, ip)| (n.clone(), *ip));
                tokio::spawn(async move {
                    if let Err(error) = relay(stream, to).await {
                        tracing::warn!(target: "usb", %error, "a device does not come through Tailscale");
                    }
                });
            }
        });
        Ok(address)
    }
}

/// The first line is the port at the client.
async fn relay<N: Network>(stream: TcpStream, to: Option<(N, IpAddr)>) -> io::Result<()> {
    let mut near = BufReader::new(stream);
    let mut line = String::new();
    timeout(HEADER, near.read_line(&mut line)).await??;
    let port = line.trim().parse().map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    let (network, who) = to.ok_or(io::ErrorKind::NotConnected)?;
    let mut far = Box::pin(timeout(DIAL, network.tcp((who, port).into())).await??);
    copy_bidirectional(&mut near, &mut far).await.map(drop)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    #[derive(Clone)]
    struct Here;
    struct NoLetters;

    impl Network for Here {
        type Tcp = TcpStream;
        type Udp = NoLetters;

        async fn tcp(&self, to: SocketAddr) -> io::Result<TcpStream> {
            TcpStream::connect(to).await
        }

        async fn udp(&self, _: SocketAddr) -> io::Result<NoLetters> {
            Ok(NoLetters)
        }
    }

    impl usbridge_tailnet::Datagrams for NoLetters {
        async fn send(&self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }

        async fn recv(&self, _: &mut [u8]) -> io::Result<usize> {
            std::future::pending().await
        }
    }

    #[tokio::test]
    async fn leads_to_who_came_last() {
        let client = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = client.local_addr().unwrap().port();
        let bridge = Bridge::default();
        let address = bridge.open().await.unwrap();
        let ask = async || {
            let mut stream = TcpStream::connect(address).await.unwrap();
            // What follows the line at once must not be lost.
            stream.write_all(format!("{port}\nhello").as_bytes()).await.unwrap();
            stream
        };
        assert_eq!(ask().await.read(&mut [0; 8]).await.unwrap_or(0), 0, "nobody came yet");

        bridge.remember(Here, Ipv4Addr::LOCALHOST.into());
        let mut broker = ask().await;
        let (mut far, _) = client.accept().await.unwrap();
        let mut text = [0; 5];
        far.read_exact(&mut text).await.unwrap();
        assert_eq!(&text, b"hello");
        far.write_all(b"right").await.unwrap();
        broker.read_exact(&mut text).await.unwrap();
        assert_eq!(&text, b"right");
    }
}
