//! Answers the agent's window, on this computer only.

mod answers;
mod machine;
mod streamer;
mod account;
mod usb;
mod access;
mod permits;
mod renewal;
mod server;

use std::sync::Arc;

use axum::{Router, extract::{Request, State}, http::StatusCode, middleware::{self, Next}};

use crate::Engine;
use access::access;
use account::account;
use answers::refuse;
use machine::machine;
use permits::permits;
use renewal::renewal;
use streamer::streamer;
use usb::usb;

pub use server::Server;

pub fn router(engine: Arc<Engine>) -> Router {
    Router::new()
        .merge(machine())
        .merge(access())
        .merge(streamer())
        .merge(account())
        .merge(usb())
        .merge(permits())
        .merge(renewal())
        .fallback(async || refuse(StatusCode::NOT_IMPLEMENTED, "This engine cannot do that yet."))
        // A window that closes must not leave a streamer half exchanged.
        .layer(middleware::from_fn(async |request: Request, next: Next| {
            tokio::spawn(next.run(request)).await.unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR, "the agent's engine made a mistake"))
        }))
        .with_state(engine)
}

type Routes = Router<Arc<Engine>>;
type Engined = State<Arc<Engine>>;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use usbridge_agent_admin::{Admin, Error, types::Policy};

    use crate::engine::tests::engine;
    use super::*;

    async fn start(folder: &Path, name: &str) -> (Arc<Engine>, Admin) {
        let engine = engine(folder);
        let socket = if cfg!(windows) { format!(r"\\.\pipe\usbridge-engine-test-{}-{name}", std::process::id()).into() } else { folder.join("admin.sock") };
        tokio::spawn({
            let (engine, socket) = (engine.clone(), socket.clone());
            async move { engine.run(&socket).await }
        });
        engine.bound().wait_for(Option::is_some).await.unwrap();
        (engine, Admin::new(socket))
    }

    #[tokio::test]
    async fn the_window_gives_and_takes_access() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, admin) = start(folder.path(), "access").await;
        assert_eq!(admin.config().await.unwrap().master_key, engine.config().master_key);
        admin.set_pin("", "2580").await.unwrap();
        admin.set_security("2580", true, false).await.unwrap();
        let refused = admin.create_share("", "Anna", &Policy::viewer(), 3600, true).await;
        assert!(matches!(refused, Err(Error::Refused(why)) if why.contains("PIN")));
        let token = admin.create_share("2580", "Anna", &Policy::viewer(), 3600, true).await.unwrap();
        let mut share = admin.shares().await.unwrap().remove(0);
        assert_eq!(share.token().unwrap(), token);
        share.label = "Anna B.".into();
        admin.change_share("2580", &share).await.unwrap();
        engine.access.hello(&(&share).into());
        assert_eq!(admin.guests_waiting().await.unwrap()[0].state, "pending");
        admin.decide(&share.id, true).await.unwrap();
        assert!(admin.decide(&share.id, true).await.is_err());
        assert_eq!(admin.guests().await.unwrap().len(), 1);
        assert_eq!(admin.budget().await.unwrap().used, 1);
        admin.delete_share("2580", &share.id).await.unwrap();
        assert!(admin.shares().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn every_page_of_the_window_gets_an_answer() {
        let folder = tempfile::tempdir().unwrap();
        let (_engine, admin) = start(folder.path(), "pages").await;
        let (a, b, c, d) = tokio::join!(admin.entitlement(), admin.usb(), admin.tailscale(), admin.account());
        assert!(a.is_ok() && b.is_ok() && c.is_ok() && d.is_ok());
        assert!(admin.certificate().await.is_ok() && admin.update_status().await.is_ok() && admin.apps().await.unwrap()[0].name == "Desktop");
        assert!(!admin.streamer_running().await.unwrap());
        admin.lock_window(true).await.unwrap();
        assert!(admin.window_locked().await.unwrap());
        for refused in [admin.restart_streamer().await, admin.set_capture("sunshine", "none").await, admin.moonlight_pin("1234").await] {
            assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
        }
    }

    #[tokio::test]
    async fn gives_way_to_another_engine() {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine(folder.path());
        let socket: PathBuf = if cfg!(windows) { format!(r"\\.\pipe\usbridge-engine-test-{}-way", std::process::id()).into() } else { folder.path().join("admin.sock") };
        engine.stop();
        engine.run(&socket).await.unwrap();
        assert!(Engine::open(&folder.path().join("config.yaml")).is_ok());
    }
}
