//! A tiny HTTP/1.1 server for tests.

use std::{collections::HashMap, sync::Arc};

use tokio::{io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader}, net::TcpListener};
use tokio_rustls::TlsAcceptor;

pub struct Request {
    pub method: String,
    /// As it was sent and signed.
    pub uri: String,
    /// Without the number that makes each request another.
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

pub struct Reply(u16, String);

impl Reply {
    pub fn json(status: u16, body: serde_json::Value) -> Self {
        Self(status, body.to_string())
    }

    pub fn text(status: u16, body: impl Into<String>) -> Self {
        Self(status, body.into())
    }
}

type Handler = Arc<dyn Fn(Request) -> Reply + Send + Sync>;

async fn answer(stream: impl AsyncRead + AsyncWrite + Unpin, handler: Handler) {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    let mut first = line.split_whitespace().map(str::to_owned);
    let (Some(method), Some(uri)) = (first.next(), first.next()) else { return };
    let mut headers = HashMap::new();
    loop {
        line.clear();
        stream.read_line(&mut line).await.unwrap();
        let Some((name, value)) = line.trim().split_once(':') else { break };
        headers.insert(name.to_lowercase(), value.trim().to_owned());
    }
    let length = headers.get("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let Reply(status, text) = handler(Request { method, path: uri.split("_n=").next().unwrap_or_default().trim_end_matches(['?', '&']).to_owned(), uri, headers, body });
    let head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", text.len());
    let _ = stream.write_all((head + &text).as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn listen(handler: Handler, tls: Option<TlsAcceptor>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (handler, tls) = (handler.clone(), tls.clone());
            tokio::spawn(async move {
                match tls {
                    Some(tls) => {
                        // Hangs up on a resumed session, as Sunshine does.
                        if let Ok(stream) = tls.accept(stream).await
                            && stream.get_ref().1.handshake_kind() != Some(rustls::HandshakeKind::Resumed)
                        {
                            answer(stream, handler).await;
                        }
                    }
                    None => answer(stream, handler).await,
                }
            });
        }
    });
    port
}

/// Serves on a free local port until the test's runtime ends. Returns the base URL.
pub async fn serve(handler: impl Fn(Request) -> Reply + Send + Sync + 'static) -> String {
    crate::init_tls();
    format!("http://127.0.0.1:{}", listen(Arc::new(handler), None).await)
}

/// The same over TLS, with a certificate nobody signed. Returns the port and
/// the hash of that.
pub async fn serve_tls(handler: impl Fn(Request) -> Reply + Send + Sync + 'static) -> (u16, [u8; 32]) {
    crate::init_tls();
    let own = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let key = rustls::pki_types::PrivateKeyDer::try_from(own.signing_key.serialize_der()).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider())).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![own.cert.der().clone()], key).unwrap();
    let hash = <sha2::Sha256 as sha2::Digest>::digest(own.cert.der()).into();
    (listen(Arc::new(handler), Some(Arc::new(config).into())).await, hash)
}
