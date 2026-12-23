//! Carries HTTP over whatever a caller came in by.

use std::{future::pending, net::{IpAddr, SocketAddr}, sync::Arc, time::Duration};

use axum::{Router, body::Body, extract::Request};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{io::{AsyncRead, AsyncWrite}, net::TcpListener, sync::watch, time::{sleep, timeout}};
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;

use crate::{Engine, api};

/// For a request to arrive, or the next one on the same connection. Clients
/// keep theirs for 90 seconds and must not find it closed.
const PATIENCE: Duration = Duration::from_secs(120);
const HANDSHAKE: Duration = Duration::from_secs(10);
const RETRY: Duration = Duration::from_secs(5);

/// Where a request came from.
#[derive(Debug, Clone, Copy)]
pub struct Peer(pub IpAddr);

pub async fn connection(stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static, router: Router, peer: Option<Peer>) {
    let service = service_fn(move |request: Request<Incoming>| {
        let mut request = request.map(Body::new);
        if let Some(peer) = peer {
            request.extensions_mut().insert(peer);
        }
        router.clone().oneshot(request)
    });
    let served = http1::Builder::new().timer(TokioTimer::new()).header_read_timeout(PATIENCE).serve_connection(TokioIo::new(stream), service).with_upgrades();
    if let Err(error) = served.await {
        tracing::debug!(target: "serve", %error, "a connection broke off");
    }
}

/// Speaks TLS first if there is `tls`.
pub async fn take(stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static, router: Router, peer: Peer, tls: Option<TlsAcceptor>) {
    let Some(tls) = tls else { return connection(stream, router, Some(peer)).await };
    match timeout(HANDSHAKE, tls.accept(stream)).await {
        Ok(Ok(stream)) => connection(stream, router, Some(peer)).await,
        // Every browser does this once with a certificate it does not know.
        Ok(Err(error)) => tracing::debug!(target: "serve", %error, "no TLS"),
        Err(_) => {}
    }
}

async fn accept(listener: &TcpListener, router: &Router, tls: Option<&TlsAcceptor>) -> ! {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                let _ = stream.set_nodelay(true);
                tokio::spawn(take(stream, router.clone(), Peer(peer.ip().to_canonical()), tls.cloned()));
            }
            // Out of handles, say: more tries at once would not help.
            Err(error) => {
                tracing::warn!(target: "serve", %error, "a connection could not be taken");
                sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

/// An address clients come to, and whether they can.
pub struct Door {
    /// None while it is to be closed.
    wanted: watch::Sender<Option<(String, u16)>>,
    bound: watch::Sender<Option<SocketAddr>>,
}

impl Door {
    pub fn new(wanted: Option<(String, u16)>) -> Self {
        Self { wanted: watch::Sender::new(wanted), bound: watch::Sender::new(None) }
    }

    pub fn move_to(&self, wanted: Option<(String, u16)>) {
        self.wanted.send_if_modified(|now| std::mem::replace(now, wanted.clone()) != wanted);
    }

    pub fn bound(&self) -> watch::Receiver<Option<SocketAddr>> {
        self.bound.subscribe()
    }

    /// Lets clients in, also after the address changes.
    async fn open(&self, router: Router, tls: Option<TlsAcceptor>) {
        let mut wanted = self.wanted.subscribe();
        loop {
            let address = wanted.borrow_and_update().clone();
            let listening = async {
                let Some((host, port)) = address else { return pending().await };
                loop {
                    match TcpListener::bind((host.as_str(), port)).await {
                        Ok(listener) => {
                            let address = listener.local_addr().ok();
                            tracing::info!(target: "serve", ?address, secure = tls.is_some(), "clients can connect");
                            self.bound.send_replace(address);
                            accept(&listener, &router, tls.as_ref()).await
                        }
                        Err(error) => {
                            tracing::error!(target: "serve", host, port, %error, "clients cannot connect: the address is not free");
                            sleep(RETRY).await;
                        }
                    }
                }
            };
            let changed = tokio::select! {
                changed = wanted.changed() => changed,
                () = listening => unreachable!("it listens for ever"),
            };
            self.bound.send_replace(None);
            if changed.is_err() {
                return;
            }
        }
    }
}

/// The API for clients, on the addresses in the settings.
pub async fn api(engine: Arc<Engine>) {
    let router = api::router(engine.clone());
    tokio::join!(engine.door.open(router.clone(), None), engine.secure_door.open(router, Some(engine.certificates.acceptor())));
}
