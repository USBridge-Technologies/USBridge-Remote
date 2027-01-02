//! The other way round: lets the tailnet reach servers that listen on this
//! computer only, on the ports they have here.

use std::{collections::HashMap, future::poll_fn, io, net::{Ipv4Addr, SocketAddr}, sync::{Arc, Mutex, OnceLock, PoisonError}, task::Poll, time::Duration};

use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy, split}, net::{TcpStream, UdpSocket}, task::JoinSet, time::{sleep, timeout}};

use crate::forward;

const PATIENCE: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_millis(200);
/// Whoever is silent for so long has no stream any more.
const SILENCE: Duration = Duration::from_secs(120);
const MAX_DATAGRAM: usize = 65_535;
/// Datagrams handed on together. A picture is hundreds of them, and one at a
/// time each costs a round through all of the node.
const BATCH: usize = 64;
const PORT_FIELD: &[u8] = b"server_port=";

/// Told of everybody who sends datagrams to a port: the port that the server
/// here sees them come from, the one they came to, and who it is. For a server
/// that has a shorter way to answer.
pub static KNOWN: OnceLock<fn(near: u16, port: u16, from: SocketAddr)> = OnceLock::new();

/// A machine others can come to.
pub trait Host: Clone + Send + Sync + 'static {
    type Door: Door;
    type Udp: Letters;

    fn listen(&self, port: u16) -> impl Future<Output = io::Result<Self::Door>> + Send;
    fn bind(&self, port: u16) -> impl Future<Output = io::Result<Self::Udp>> + Send;
    /// Asked for every connection and every datagram.
    fn admits(&self, _from: SocketAddr) -> impl Future<Output = bool> + Send {
        async { true }
    }
}

pub trait Door: Send + Sync + 'static {
    type Stream: AsyncRead + AsyncWrite + Send + Unpin + 'static;

    fn accept(&self) -> impl Future<Output = io::Result<(Self::Stream, SocketAddr)>> + Send;
}

/// Datagrams with many others.
pub trait Letters: Send + Sync + 'static {
    fn send_to(&self, data: &[u8], to: SocketAddr) -> impl Future<Output = io::Result<()>> + Send;
    fn recv_from(&self, buffer: &mut [u8]) -> impl Future<Output = io::Result<(usize, SocketAddr)>> + Send;
}

/// Dropping it closes the ports and all that came through them.
pub struct Inbound<H> {
    host: H,
    tasks: Arc<Mutex<Tasks>>,
}

#[derive(Default)]
struct Tasks {
    running: JoinSet<()>,
    udp: Vec<u16>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<H: Host> Inbound<H> {
    pub fn new(host: H) -> Self {
        Self { host, tasks: Arc::default() }
    }

    /// Every connection to `port` goes to the same port, or to `local`.
    pub async fn tcp(&self, port: u16, local: u16) -> io::Result<()> {
        self.serve(port, move |far| async move {
            let mut far = far;
            let mut near = dial(local).await?;
            tokio::io::copy_bidirectional(&mut far, &mut near).await.map(drop)
        })
        .await
    }

    /// The handshake of a stream. The ports for its picture and sound are
    /// opened before the client learns of them.
    pub async fn rtsp(&self, port: u16) -> io::Result<()> {
        // Not a strong one: it would keep itself alive.
        let (host, tasks) = (self.host.clone(), Arc::downgrade(&self.tasks));
        self.serve(port, move |far| {
            let (host, tasks) = (host.clone(), tasks.clone());
            async move {
                let (mut from_far, mut to_far) = split(far);
                let (mut from_near, mut to_near) = dial(port).await?.into_split();
                let answers = async {
                    let mut names = Names::default();
                    let mut buffer = vec![0; 32 << 10];
                    loop {
                        let n = from_near.read(&mut buffer).await?;
                        if n == 0 {
                            return to_far.shutdown().await;
                        }
                        for port in names.find(&buffer[..n]) {
                            let Some(tasks) = tasks.upgrade() else { return Ok(()) };
                            if let Err(error) = open(&host, &tasks, port).await {
                                tracing::warn!(target: "tailnet", port, %error, "a stream does not reach the tailnet");
                            }
                        }
                        to_far.write_all(&buffer[..n]).await?;
                    }
                };
                let requests = async {
                    copy(&mut from_far, &mut to_near).await?;
                    to_near.shutdown().await
                };
                tokio::try_join!(answers, requests).map(drop)
            }
        })
        .await
    }

    pub async fn udp(&self, port: u16) -> io::Result<()> {
        open(&self.host, &self.tasks, port).await
    }

    /// Hands every connection to `handle`.
    pub async fn serve<F>(&self, port: u16, handle: impl Fn(<H::Door as Door>::Stream) -> F + Send + 'static) -> io::Result<()>
    where
        F: Future<Output = io::Result<()>> + Send + 'static,
    {
        self.serve_with(port, move |stream, _| handle(stream)).await
    }

    pub async fn serve_with<F>(&self, port: u16, handle: impl Fn(<H::Door as Door>::Stream, SocketAddr) -> F + Send + 'static) -> io::Result<()>
    where
        F: Future<Output = io::Result<()>> + Send + 'static,
    {
        let door = self.host.listen(port).await?;
        let host = self.host.clone();
        lock(&self.tasks).running.spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                let Ok((stream, from)) = door.accept().await else {
                    sleep(RETRY).await;
                    continue;
                };
                while connections.try_join_next().is_some() {}
                let handled = handle(stream, from);
                let host = host.clone();
                connections.spawn(async move {
                    if !host.admits(from).await {
                        return;
                    }
                    if let Err(error) = handled.await {
                        tracing::debug!(target: "tailnet", port, %error, "a connection from the tailnet ended");
                    }
                });
            }
        });
        Ok(())
    }
}

async fn dial(port: u16) -> io::Result<TcpStream> {
    let near = timeout(PATIENCE, TcpStream::connect((Ipv4Addr::LOCALHOST, port))).await??;
    near.set_nodelay(true)?;
    Ok(near)
}

async fn open<H: Host>(host: &H, tasks: &Mutex<Tasks>, port: u16) -> io::Result<()> {
    {
        let mut tasks = lock(tasks);
        if tasks.udp.contains(&port) {
            return Ok(());
        }
        tasks.udp.push(port);
    }
    match host.bind(port).await {
        Ok(far) => {
            lock(tasks).running.spawn(letters(host.clone(), Arc::new(far), port));
            Ok(())
        }
        Err(error) => {
            lock(tasks).udp.retain(|p| *p != port);
            Err(error)
        }
    }
}

/// Everybody has a socket of their own here: the server tells them apart by
/// it.
async fn letters<H: Host>(host: H, far: Arc<H::Udp>, port: u16) {
    let mut near: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
    let mut answers = JoinSet::new();
    let mut buffer = vec![0; MAX_DATAGRAM];
    loop {
        while let Some(gone) = answers.try_join_next() {
            if let Ok(gone) = gone {
                near.remove(&gone);
            }
        }
        let Ok((n, from)) = far.recv_from(&mut buffer).await else {
            sleep(RETRY).await;
            continue;
        };
        if !host.admits(from).await {
            continue;
        }
        let socket = match near.get(&from) {
            Some(socket) => socket.clone(),
            None => {
                let Ok(socket) = forward::local_udp() else { continue };
                if socket.connect((Ipv4Addr::LOCALHOST, port)).await.is_err() {
                    continue;
                }
                if let (Some(known), Ok(local)) = (KNOWN.get(), socket.local_addr()) {
                    known(local.port(), port, from);
                }
                let socket = Arc::new(socket);
                near.insert(from, socket.clone());
                answers.spawn(answer(far.clone(), socket.clone(), from));
                socket
            }
        };
        let _ = socket.send(&buffer[..n]).await;
    }
}

async fn answer<U: Letters>(far: Arc<U>, near: Arc<UdpSocket>, to: SocketAddr) -> SocketAddr {
    let mut buffer = vec![0; MAX_DATAGRAM];
    loop {
        match timeout(SILENCE, near.recv(&mut buffer)).await {
            Ok(Ok(n)) => {
                let mut batch = vec![buffer[..n].to_vec()];
                while batch.len() < BATCH && let Ok(n) = near.try_recv(&mut buffer) {
                    batch.push(buffer[..n].to_vec());
                }
                together(batch.iter().map(|data| far.send_to(data, to))).await;
            }
            // The server does not listen, at least not yet.
            Ok(Err(_)) => sleep(RETRY).await,
            Err(_) => return to,
        }
    }
}

/// Starts them in this order and waits for all. What fails is lost, as
/// datagrams are.
async fn together<F: Future>(all: impl Iterator<Item = F>) {
    let mut waiting: Vec<_> = all.map(Box::pin).collect();
    poll_fn(|context| {
        waiting.retain_mut(|one| one.as_mut().poll(context).is_pending());
        if waiting.is_empty() { Poll::Ready(()) } else { Poll::Pending }
    })
    .await;
}

/// Finds the ports a server names, also if one is split between two reads.
#[derive(Default)]
struct Names {
    rest: Vec<u8>,
}

impl Names {
    fn find(&mut self, data: &[u8]) -> Vec<u16> {
        self.rest.extend_from_slice(data);
        let mut ports = Vec::new();
        let mut from = 0;
        let kept = loop {
            let Some(at) = self.rest[from..].windows(PORT_FIELD.len()).position(|w| w == PORT_FIELD) else {
                break self.rest.len().saturating_sub(PORT_FIELD.len() - 1).max(from);
            };
            let start = from + at + PORT_FIELD.len();
            let Some(length) = self.rest[start..].iter().position(|b| !b.is_ascii_digit()) else { break from + at };
            let port = std::str::from_utf8(&self.rest[start..start + length]).ok().and_then(|p| p.parse().ok());
            ports.extend(port.filter(|p: &u16| *p > 1024));
            from = start + length;
        };
        self.rest.drain(..kept);
        ports
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_found_in_pieces() {
        let mut names = Names::default();
        assert_eq!(names.find(b"Transport: server_port=47998-47999\r\nX: server_po"), [47998]);
        assert_eq!(names.find(b"rt=480"), [0; 0]);
        assert_eq!(names.find(b"00\r\n\r\nserver_port=80;"), [48000]);
        assert!(names.rest.len() < PORT_FIELD.len());
    }

    #[cfg(not(target_os = "macos"))]
    mod outside {
        pub use tokio::net::TcpListener;

        use super::*;

        pub const OUTSIDE: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);

        #[derive(Clone)]
        pub struct Outside;
        impl Host for Outside {
            type Door = TcpListener;
            type Udp = UdpSocket;
            async fn listen(&self, port: u16) -> io::Result<TcpListener> {
                TcpListener::bind((OUTSIDE, port)).await
            }
            async fn bind(&self, port: u16) -> io::Result<UdpSocket> {
                UdpSocket::bind((OUTSIDE, port)).await
            }
            async fn admits(&self, from: SocketAddr) -> bool {
                from.ip() != OUTSIDE
            }
        }
        impl Door for TcpListener {
            type Stream = TcpStream;
            async fn accept(&self) -> io::Result<(TcpStream, SocketAddr)> {
                TcpListener::accept(self).await
            }
        }
        impl Letters for UdpSocket {
            async fn send_to(&self, data: &[u8], to: SocketAddr) -> io::Result<()> {
                UdpSocket::send_to(self, data, to).await.map(drop)
            }
            async fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
                UdpSocket::recv_from(self, buffer).await
            }
        }
    }

    /// Another address of this computer plays the tailnet; macOS has only one.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn a_stream_is_reached_from_outside() {
        use outside::{OUTSIDE, Outside, TcpListener};

        let video = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let video_port = video.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut buffer = [0; 64];
            loop {
                let (n, from) = video.recv_from(&mut buffer).await.unwrap();
                let answer = format!("{} {}", from.port(), String::from_utf8_lossy(&buffer[..n]));
                video.send_to(answer.as_bytes(), from).await.unwrap();
            }
        });
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut client, _) = server.accept().await.unwrap();
            let mut request = [0; 5];
            client.read_exact(&mut request).await.unwrap();
            client.write_all(format!("Transport: server_port={video_port}\r\n\r\n").as_bytes()).await.unwrap();
        });

        let inbound = Inbound::new(Outside);
        inbound.rtsp(port).await.unwrap();
        let mut client = TcpStream::connect((OUTSIDE, port)).await.unwrap();
        client.write_all(b"SETUP").await.unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).await.unwrap();
        assert!(answer.contains(&video_port.to_string()));

        // Two who watch are two for the streamer, too.
        let mut seen = Vec::new();
        for name in ["one", "two"] {
            let viewer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let mut buffer = [0; 64];
            viewer.send_to(name.as_bytes(), (OUTSIDE, video_port)).await.unwrap();
            let (n, from) = timeout(PATIENCE, viewer.recv_from(&mut buffer)).await.unwrap().unwrap();
            assert_eq!(from, (OUTSIDE, video_port).into());
            let answer = String::from_utf8_lossy(&buffer[..n]).into_owned();
            assert!(answer.ends_with(name));
            seen.push(answer.split(' ').next().unwrap().to_owned());
        }
        assert_ne!(seen[0], seen[1]);

        let stranger = UdpSocket::bind((OUTSIDE, 0)).await.unwrap();
        stranger.send_to(b"hey", (OUTSIDE, video_port)).await.unwrap();
        assert!(timeout(RETRY, stranger.recv_from(&mut [0; 64])).await.is_err());

        drop(inbound);
        sleep(Duration::from_millis(50)).await;
        assert!(UdpSocket::bind((OUTSIDE, video_port)).await.is_ok(), "the port is free again");
    }
}
