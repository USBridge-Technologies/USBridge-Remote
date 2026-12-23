//! The owner's list of guests, and what guests ask for themselves.

use std::{collections::HashMap, sync::Arc};

use axum::{Extension, body::Bytes, extract::{Path, State}, http::StatusCode, response::Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use usbridge_agent_admin::types::Share;

use super::{Api, guard::Caller, reply::{fail, ok, parse}};
use crate::access;

#[derive(Serialize)]
struct View {
    #[serde(flatten)]
    share: Share,
    /// `local`, or the network an invited guest comes over.
    access: &'static str,
    live: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<access::State>,
}

pub async fn list(State(api): State<Arc<Api>>) -> Response {
    let access = &api.engine.access;
    let sessions: HashMap<_, _> = access.sessions().into_iter().map(|s| (s.share_id, s.state)).collect();
    let now = Utc::now().timestamp();
    let guests: Vec<_> = access.list().into_iter().map(|share| View {
        access: match share.network.as_str() {
            _ if share.local => "local",
            "tailscale" => "tailscale",
            _ => "headscale",
        },
        live: share.live(now),
        session: sessions.get(&share.id).copied(),
        // The token itself is shown only in the agent's own window.
        share: Share { local_secret: String::new(), ..share },
    }).collect();
    let budget = api.engine.budget();
    ok("guests", json!({ "live": budget.used, "free_limit": budget.limit, "paid": budget.paid, "budget": budget, "guests": guests }))
}

pub async fn revoke(State(api): State<Arc<Api>>, Path(id): Path<String>) -> Response {
    match api.engine.access.revoke(&id) {
        Ok(()) => ok("guest_revoked", ()),
        Err(error) => fail(StatusCode::NOT_FOUND, "no_such_guest", &error.to_string()),
    }
}

pub async fn end(State(api): State<Arc<Api>>, Path(id): Path<String>) -> Response {
    api.engine.access.end(&id, "kicked");
    ok("session_ended", ())
}

pub async fn decide(State(api): State<Arc<Api>>, Path(id): Path<String>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Decision {
        allow: bool,
    }
    let Decision { allow } = parse(&body)?;
    if api.engine.access.decide(&id, allow) { Ok(ok("decided", ())) } else { Err(fail(StatusCode::CONFLICT, "nothing_pending", "")) }
}

/// A guest asks to be let in.
pub async fn hello(State(api): State<Arc<Api>>, Extension(Caller(guest)): Extension<Caller>) -> Response {
    let Some(guest) = guest else { return fail(StatusCode::FORBIDDEN, "guest_only", "") };
    let state = api.engine.access.hello(&guest);
    ok("guest_hello", json!({ "state": state, "role": guest.role, "email": guest.email }))
}

pub async fn me(State(api): State<Arc<Api>>, Extension(Caller(guest)): Extension<Caller>) -> Response {
    let Some(guest) = guest else { return fail(StatusCode::FORBIDDEN, "guest_only", "") };
    let state = api.engine.access.sessions().into_iter().find(|s| s.share_id == guest.share_id).map(|s| s.state);
    let state = state.map_or(json!("none"), |s| json!(s));
    ok("guest_me", json!({ "state": state, "role": guest.role, "email": guest.email }))
}
