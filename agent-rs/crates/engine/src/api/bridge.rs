//! What a browser sends over its connection with the USBridge Streamer. A
//! page that came by HTTPS may not connect to the agent itself, so the
//! streamer passes it on. The first line says what it is.

use std::{io, net::Ipv4Addr, sync::Arc, time::Duration};

use axum::Router;
use futures_util::StreamExt;
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, BufReader, copy_bidirectional}, net::{TcpListener, TcpStream}, time::{sleep, timeout}};
use tokio_util::codec::{Framed, LengthDelimitedCodec};

use super::clipboard;
use crate::{Engine, serve};

const HEADER: Duration = Duration::from_secs(5);
const LONGEST: u64 = 256;

pub async fn open(engine: Arc<Engine>, listener: TcpListener) {
    let router = super::router(engine.clone());
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            sleep(Duration::from_millis(200)).await;
            continue;
        };
        let _ = stream.set_nodelay(true);
        let (engine, router) = (engine.clone(), router.clone());
        tokio::spawn(async move {
            if let Err(error) = take(&engine, router, stream).await {
                tracing::debug!(target: "serve", %error, "a browser left");
            }
        });
    }
}

/// Messages, each with its length in front.
fn messages(stream: BufReader<TcpStream>) -> Framed<BufReader<TcpStream>, LengthDelimitedCodec> {
    LengthDelimitedCodec::builder().length_field_length(2).max_frame_length(u16::MAX.into()).new_framed(stream)
}

async fn take(engine: &Arc<Engine>, router: Router, stream: TcpStream) -> io::Result<()> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    timeout(HEADER, (&mut stream).take(LONGEST).read_line(&mut line)).await??;
    match line.trim_end().split_once(' ').unwrap_or((line.trim_end(), "")) {
        // It comes from this computer, but whoever sent it does not: without
        // an address it gets nothing that is only for programs here.
        ("API", _) => serve::connection(stream, router, None).await,
        ("CLIPBOARD", _) => clipboard::share_with_browser(engine, messages(stream)).await,
        ("ATTACH", _) => {
            let port = engine.usb.port(&engine.config());
            let mut broker = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
            copy_bidirectional(&mut stream, &mut broker).await?;
        }
        ("GAMEPAD" | "PEN", id) => {
            let device = engine.usb.browser.take(id).ok_or(io::ErrorKind::NotFound)?;
            let mut messages = messages(stream);
            while let Some(message) = messages.next().await {
                device.tell(&message?);
            }
        }
        _ => return Err(io::ErrorKind::InvalidData.into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use futures_util::SinkExt;
    use serde_json::{Value, json};
    use tokio::{io::AsyncWriteExt, time::Instant};
    use usbridge_agent_admin::types::{Caps, Policy};
    use usbridge_clipboard::{Memory, Raw};

    use super::*;
    use crate::{access::Principal, engine::{Desk, tests::engine_with}, usb::browser::Kind};

    async fn start(folder: &std::path::Path, desk: Desk) -> (Arc<Engine>, std::net::SocketAddr) {
        let engine = engine_with(folder, desk);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(open(engine.clone(), listener));
        (engine, address)
    }

    async fn say(bridge: std::net::SocketAddr, line: &str) -> TcpStream {
        let mut stream = TcpStream::connect(bridge).await.unwrap();
        stream.write_all(line.as_bytes()).await.unwrap();
        stream
    }

    #[tokio::test]
    async fn a_browser_does_not_get_the_key() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, bridge) = start(folder.path(), Desk::none()).await;
        let ask = async |path: &str| {
            let mut stream = say(bridge, &format!("API\nGET {path} HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-For: 127.0.0.1\r\nConnection: close\r\n\r\n")).await;
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            answer
        };
        assert!(ask("/api/healthz").await.starts_with("HTTP/1.1 200"));
        let refused = ask("/api/auth/qr/link").await;
        assert!(refused.starts_with("HTTP/1.1 403") && !refused.contains(&engine.config().master_key), "{refused}");
    }

    #[tokio::test]
    async fn a_device_is_there_as_long_as_its_browser() {
        // Elsewhere there may be only one address for "here".
        if TcpListener::bind("127.0.0.2:0").await.is_err() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let (engine, bridge) = start(folder.path(), Desk::none()).await;
        let ticket = engine.usb.browser.make(Kind::Gamepad, "secret").await.unwrap();
        let mut browser = messages(BufReader::new(say(bridge, &format!("GAMEPAD {}\n", ticket.id)).await));
        browser.send([0; 12].as_slice()).await.unwrap();
        // Somebody else cannot have it too.
        let mut other = say(bridge, &format!("GAMEPAD {}\n", ticket.id)).await;
        assert_eq!(other.read(&mut [0; 1]).await.unwrap_or(0), 0);
        assert!(TcpStream::connect(ticket.address).await.is_ok());
        drop(browser);
        let until = Instant::now() + Duration::from_secs(5);
        while TcpListener::bind(ticket.address).await.is_err() {
            assert!(Instant::now() < until, "it is still there");
            sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn the_clipboard_is_for_all_guests_or_for_none() {
        let folder = tempfile::tempdir().unwrap();
        let memory = Memory::default();
        memory.copy(Raw::Text("mine".into()));
        let (engine, bridge) = start(folder.path(), Desk { clipboard: Box::new(memory.clone()), ..Desk::none() }).await;
        let connect = async || messages(BufReader::new(say(bridge, "CLIPBOARD\n").await));
        let first: Value = serde_json::from_slice(&connect().await.next().await.unwrap().unwrap()).unwrap();
        assert_eq!(first["text"], "mine");
        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW | Caps::CLIPBOARD_IN, ..Default::default() }, 0, false).unwrap();
        engine.access.hello(&Principal::from(&share));
        let mut line = connect().await;
        assert!(timeout(Duration::from_millis(200), line.next()).await.is_err());
        line.send(json!({ "kind": "text", "text": "yours" }).to_string().as_bytes()).await.unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !matches!(memory.get(), Some(Raw::Text(text)) if text == "yours") {
            assert!(Instant::now() < until, "nothing was put there");
            sleep(Duration::from_millis(20)).await;
        }
    }
}
