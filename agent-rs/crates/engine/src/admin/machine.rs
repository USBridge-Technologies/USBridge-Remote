//! This computer: its address, settings and news.

use axum::{Json, Router, body::Bytes, extract::State, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;

use super::{Engined, Routes, answers::{done, parse, told, work}};

pub(super) fn machine() -> Routes {
    #[derive(Deserialize)]
    struct Address {
        host: String,
        port: u16,
    }
    #[derive(Deserialize)]
    struct Secure {
        port: u16,
        enabled: bool,
    }
    #[derive(Deserialize)]
    struct Server {
        url: String,
    }
    #[derive(Deserialize)]
    struct Switch {
        value: bool,
    }
    Router::new()
        .route("/ping", get(async || Json(json!({}))))
        .route("/config", get(async |State(e): Engined| Json(e.config().for_window())))
        .route("/token/regenerate-master-key", post(async |State(e): Engined| told(e.regenerate_key().await.map(|c| c.for_window()))))
        .route("/token/listen-addr", post(async |State(e): Engined, body: Bytes| {
            let Address { host, port } = parse(&body)?;
            work(e, move |e| Ok(e.listen_on(&host, port)?.for_window())).await
        }))
        .route("/token/tls-addr", post(async |State(e): Engined, body: Bytes| {
            let Secure { port, enabled } = parse(&body)?;
            work(e, move |e| Ok(e.listen_securely(port, enabled)?.for_window())).await
        }))
        .route("/token/cert-status", get(async |State(e): Engined| Json(e.certificate())))
        .route("/token/tailscale-control-url", post(async |State(e): Engined, body: Bytes| {
            let Server { url } = parse(&body)?;
            work(e, move |e| Ok(e.set_control_server(&url)?.for_window())).await
        }))
        .route("/ts/status", get(async |State(e): Engined| Json(e.tailnet.shown())))
        .route("/ts/login", post(async |State(e): Engined| told(e.sign_in_to_tailnet().await.map(|url| json!({ "url": url })))))
        .route("/ts/logout", post(async |State(e): Engined| told(done(e.sign_out_of_tailnet().await))))
        .route("/token/remote-window-lock", get(async |State(e): Engined| Json(json!({ "value": e.config().window_lock() }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            work(e, move |e| done(e.change(|c| c.remote_window_lock = Some(value)).map(drop))).await
        }))
        .route("/token/send-sas", post(async || told(done(usbridge_agent_host::service::ask_for_attention()))))
        .route("/engine/relinquish", post(async |State(e): Engined| {
            e.stop();
            Json(json!({}))
        }))
}
