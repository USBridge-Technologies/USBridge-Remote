//! Carries HTTP over whatever a caller came in by.

use std::{net::{IpAddr, SocketAddr}, sync::Arc, time::Duration};

use axum::{Router, body::Body, extract::Request};
use hyper::{body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::{io::{AsyncRead, AsyncWrite}, net::TcpListener, time::sleep};
use tower::ServiceExt;

use crate::{Engine, api};

/// For a request to arrive, or the next one on the same connection. Clients
/// keep theirs for 90 seconds and must not find it closed.
const PATIENCE: Duration = Duration::from_secs(120);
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

async fn accept(listener: &TcpListener, router: &Router) -> ! {
    loop {
        match listener.accept().await {
            Ok((stream, peer)) => {
                let _ = stream.set_nodelay(true);
                tokio::spawn(connection(stream, router.clone(), Some(Peer(peer.ip().to_canonical()))));
            }
            // Out of handles, say: more tries at once would not help.
            Err(error) => {
                tracing::warn!(target: "serve", %error, "a connection could not be taken");
                sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

/// The API for clients, on the address in the settings, also after it changes.
pub async fn api(engine: Arc<Engine>) {
    let router = api::router(engine.clone());
    let mut address = engine.address();
    loop {
        let (host, port) = address.borrow_and_update().clone();
        let listening = async {
            loop {
                match TcpListener::bind((host.as_str(), port)).await {
                    Ok(listener) => {
                        engine.set_bound(listener.local_addr().ok());
                        accept(&listener, &router).await
                    }
                    Err(error) => {
                        tracing::error!(target: "serve", host, port, %error, "clients cannot connect: the address is not free");
                        sleep(RETRY).await;
                    }
                }
            }
        };
        let changed = tokio::select! {
            changed = address.changed() => changed,
            () = listening => unreachable!("it listens for ever"),
        };
        engine.set_bound(None::<SocketAddr>);
        if changed.is_err() {
            return;
        }
    }
}
