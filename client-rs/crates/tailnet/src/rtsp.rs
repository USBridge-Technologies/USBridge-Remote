//! Relays the RTSP handshake and puts loopback ports in place of the
//! streamer's UDP ports.

use std::{collections::HashMap, io, net::SocketAddr, sync::atomic::{AtomicBool, Ordering}};

use tokio::{io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split}, net::TcpStream, sync::Mutex, task::JoinSet};

use crate::{Network, forward};

/// Where every Sunshine-like streamer listens for ENet control. Some do not
/// say so in the handshake, and moonlight-common-c then assumes this port.
const CONTROL_PORT: u16 = 47999;
const PORT_FIELD: &str = "server_port=";
const MAX_HEADER: usize = 64 * 1024;

#[derive(Default)]
struct Streams {
    /// Loopback port by the streamer's port.
    ports: HashMap<u16, u16>,
    tasks: JoinSet<()>,
}

pub struct Session<N> {
    network: N,
    remote: SocketAddr,
    streams: Mutex<Streams>,
}

impl<N: Network> Session<N> {
    pub fn new(network: N, remote: SocketAddr) -> Self {
        Self { network, remote, streams: Mutex::default() }
    }

    pub async fn relay(&self, client: TcpStream) -> io::Result<()> {
        let (mut from_server, mut to_server) = split(forward::connect(&self.network, self.remote).await?);
        let (mut from_client, mut to_client) = client.into_split();
        let control_setup = AtomicBool::new(false);
        let requests = async {
            while let Some(header) = read_header(&mut from_client).await? {
                // Set before the server can answer.
                control_setup.store(is_control_setup(&header), Ordering::Release);
                to_server.write_all(header.as_bytes()).await?;
                copy_body(&header, &mut from_client, &mut to_server).await?;
            }
            to_server.shutdown().await
        };
        let responses = async {
            while let Some(header) = read_header(&mut from_server).await? {
                let header = self.rewrite(header, control_setup.load(Ordering::Acquire)).await?;
                to_client.write_all(header.as_bytes()).await?;
                if content_length(&header).is_none() {
                    // The body, if there is one, ends with the connection.
                    tokio::io::copy(&mut from_server, &mut to_client).await?;
                    break;
                }
                copy_body(&header, &mut from_server, &mut to_client).await?;
            }
            to_client.shutdown().await
        };
        tokio::pin!(requests, responses);
        // The client may finish sending long before the answer arrives.
        tokio::select! {
            result = &mut responses => result,
            result = &mut requests => { result?; responses.await }
        }
    }

    async fn rewrite(&self, header: String, control_setup: bool) -> io::Result<String> {
        match server_port(&header) {
            Some(port) => Ok(with_server_port(&header, self.local_port(port).await?)),
            None if control_setup => Ok(with_server_port(&header, self.local_port(CONTROL_PORT).await?)),
            None => Ok(header),
        }
    }

    async fn local_port(&self, remote_port: u16) -> io::Result<u16> {
        let mut streams = self.streams.lock().await;
        if let Some(port) = streams.ports.get(&remote_port) {
            return Ok(*port);
        }
        let remote = SocketAddr::new(self.remote.ip(), remote_port);
        let port = forward::udp(&self.network, remote, &mut streams.tasks).await?;
        streams.ports.insert(remote_port, port);
        tracing::info!(target: "tailnet", remote_port, port, "forwarding a stream");
        Ok(port)
    }
}

/// Up to and including the blank line; `None` when the peer is done.
async fn read_header(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<String>> {
    let mut header = Vec::with_capacity(512);
    // Byte by byte, so nothing of the body is taken. Headers are tiny.
    while !header.ends_with(b"\r\n\r\n") {
        match from.read_u8().await {
            Ok(byte) if header.len() < MAX_HEADER => header.push(byte),
            Ok(_) => return Err(io::Error::new(io::ErrorKind::InvalidData, "RTSP header too long")),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof && header.is_empty() => return Ok(None),
            Err(e) => return Err(e),
        }
    }
    String::from_utf8(header).map(Some).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "RTSP header is not text"))
}

async fn copy_body(header: &str, from: &mut (impl AsyncRead + Unpin), to: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
    if let Some(length) = content_length(header).filter(|n| *n > 0) {
        tokio::io::copy(&mut from.take(length), to).await?;
    }
    Ok(())
}

fn field<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.lines().skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn content_length(header: &str) -> Option<u64> {
    field(header, "Content-length")?.parse().ok()
}

fn is_control_setup(request: &str) -> bool {
    let line = request.lines().next().unwrap_or_default();
    line.starts_with("SETUP ") && line.contains("streamid=control")
}

fn server_port(header: &str) -> Option<u16> {
    let (_, rest) = field(header, "Transport")?.split_once(PORT_FIELD)?;
    let digits = rest.split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok().filter(|p| *p > 1024)
}

/// Names `port` in the Transport field, adding either where missing.
fn with_server_port(header: &str, port: u16) -> String {
    let mut out = String::with_capacity(header.len() + 40);
    let mut named = false;
    for line in header.trim_end_matches("\r\n").split("\r\n") {
        let is_transport = line.split_once(':').is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("Transport"));
        if !is_transport || named {
            out.push_str(line);
        } else if let Some((before, rest)) = line.split_once(PORT_FIELD) {
            let after = rest.find([';', ' ']).map_or("", |i| &rest[i..]);
            out.push_str(&format!("{before}{PORT_FIELD}{port}-{}{after}", u32::from(port) + 1));
        } else {
            out.push_str(&format!("{line};{PORT_FIELD}{port}"));
        }
        named |= is_transport;
        out.push_str("\r\n");
    }
    if !named {
        out.push_str(&format!("Transport: {PORT_FIELD}{port}\r\n"));
    }
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::{net::{TcpListener, UdpSocket}, time::timeout};

    use super::*;
    use crate::{Forward, testing::System};

    #[test]
    fn ports_are_found_and_replaced() {
        let answer = "RTSP/1.0 200 OK\r\nCSeq: 3\r\nTransport: server_port=48100-48101;x=1\r\n\r\n";
        assert_eq!(server_port(answer), Some(48100));
        assert_eq!(with_server_port(answer, 5000), "RTSP/1.0 200 OK\r\nCSeq: 3\r\nTransport: server_port=5000-5001;x=1\r\n\r\n");
        assert_eq!(server_port("RTSP/1.0 200 OK\r\nTransport: server_port=80\r\n\r\n"), None);
    }

    #[test]
    fn a_missing_port_or_field_is_added() {
        assert_eq!(with_server_port("RTSP/1.0 200 OK\r\nTransport: a=b\r\n\r\n", 5000), "RTSP/1.0 200 OK\r\nTransport: a=b;server_port=5000\r\n\r\n");
        assert_eq!(with_server_port("RTSP/1.0 200 OK\r\n\r\n", 5000), "RTSP/1.0 200 OK\r\nTransport: server_port=5000\r\n\r\n");
        assert!(is_control_setup("SETUP streamid=control/13/0 RTSP/1.0\r\n\r\n"));
        assert!(!is_control_setup("SETUP streamid=video RTSP/1.0\r\n\r\n"));
    }

    async fn exchange(port: u16, request: &str) -> String {
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client.write_all(request.as_bytes()).await.unwrap();
        let mut answer = String::new();
        timeout(Duration::from_secs(5), client.read_to_string(&mut answer)).await.expect("an answer").unwrap();
        answer
    }

    /// One request per connection, as moonlight-common-c does it.
    #[tokio::test]
    async fn a_session_is_relayed_with_its_streams() {
        let video = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let video_port = video.local_addr().unwrap().port();
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let forward = Forward::stream(System, server.local_addr().unwrap()).await.unwrap();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = server.accept().await.unwrap();
                let request = read_header(&mut socket).await.unwrap().unwrap();
                let answer = if request.starts_with("DESCRIBE") {
                    "RTSP/1.0 200 OK\r\n\r\nsprop-parameter-sets=AAAA\n".to_owned()
                } else if request.starts_with("ANNOUNCE") {
                    let mut body = vec![0; content_length(&request).unwrap() as usize];
                    socket.read_exact(&mut body).await.unwrap();
                    format!("RTSP/1.0 200 OK\r\nX-Body: {}\r\n\r\n", String::from_utf8(body).unwrap())
                } else if is_control_setup(&request) {
                    "RTSP/1.0 200 OK\r\nCSeq: 5\r\n\r\n".to_owned()
                } else {
                    format!("RTSP/1.0 200 OK\r\nTransport: server_port={video_port}\r\n\r\n")
                };
                socket.write_all(answer.as_bytes()).await.unwrap();
            }
        });

        let described = exchange(forward.port(), "DESCRIBE x RTSP/1.0\r\n\r\n").await;
        assert!(described.ends_with("\r\n\r\nsprop-parameter-sets=AAAA\n"));
        assert!(exchange(forward.port(), "ANNOUNCE x RTSP/1.0\r\nContent-length: 5\r\n\r\nhello").await.contains("X-Body: hello"));

        let setup = "SETUP streamid=video RTSP/1.0\r\n\r\n";
        let local = server_port(&exchange(forward.port(), setup).await).unwrap();
        assert_ne!(local, video_port);
        assert_eq!(server_port(&exchange(forward.port(), setup).await), Some(local), "one forward per stream");
        let control = server_port(&exchange(forward.port(), "SETUP streamid=control/13/0 RTSP/1.0\r\n\r\n").await).unwrap();
        assert!(control != local && control != CONTROL_PORT);

        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.send_to(b"PING", ("127.0.0.1", local)).await.unwrap();
        let mut buffer = [0; 1500];
        let (n, from) = timeout(Duration::from_secs(5), video.recv_from(&mut buffer)).await.expect("the ping").unwrap();
        assert_eq!(&buffer[..n], b"PING");
        video.send_to(&[7; 1392], from).await.unwrap();
        assert_eq!(timeout(Duration::from_secs(5), client.recv(&mut buffer)).await.expect("video").unwrap(), 1392);
    }
}
