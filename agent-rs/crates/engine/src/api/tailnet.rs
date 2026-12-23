//! Whether clients can come over Tailscale, and signing in from afar.

use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::StatusCode, response::Response};
use serde::{Deserialize, Serialize};
use usbridge_agent_admin::types::Tailscale;

use super::{Api, reply::{fail, ok, parse}};

#[derive(Serialize)]
pub struct Status {
    running: bool,
    logged_in: bool,
    backend: String,
    dns_name: String,
    host_name: String,
    ip4: String,
    auth_url: String,
}

impl From<Tailscale> for Status {
    fn from(shown: Tailscale) -> Self {
        let Tailscale { running, logged_in, backend, auth_url, me, .. } = shown;
        Self { running, logged_in, backend, dns_name: me.dns_name, host_name: me.host_name, ip4: me.ip4, auth_url }
    }
}

pub(super) async fn status(State(api): State<Arc<Api>>) -> Response {
    ok("tailscale_status", Status::from(api.engine.tailnet.shown()))
}

pub(super) async fn register(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    #[serde(default)]
    #[derive(Default)]
    struct Wanted {
        auth_key: String,
        hostname: String,
    }
    let Wanted { auth_key, hostname } = parse(&body)?;
    api.engine.join_tailnet(&auth_key, &hostname).await.map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, "tailscale_register_failed", &e.to_string()))?;
    Ok(ok("tailscale_registered", Status::from(api.engine.tailnet.shown())))
}
