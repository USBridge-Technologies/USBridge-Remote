//! The owner's list of guests, and what guests ask for themselves.

use std::{collections::HashMap, sync::Arc};

use axum::{Extension, body::Bytes, extract::{Path, State}, http::StatusCode, response::Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use usbridge_agent_admin::types::Share;

use super::{Api, guard::Caller, reply::{fail, ok, parse}};
use crate::{access::{self, AccessError}, invite::InviteError};

#[derive(Serialize)]
struct View {
    #[serde(flatten)]
    share: Share,
    /// `local`, or the network an invited guest comes over.
    access: &'static str,
    live: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    session: Option<access::State>,
    /// What the server says of an invitation.
    #[serde(skip_serializing_if = "String::is_empty")]
    status: String,
    #[serde(skip_serializing_if = "is_zero")]
    accepted_at: i64,
    #[serde(skip_serializing_if = "is_zero")]
    cloud_last_seen: i64,
}

fn is_zero(number: &i64) -> bool {
    *number == 0
}

pub async fn list(State(api): State<Arc<Api>>) -> Response {
    let access = &api.engine.access;
    let sessions: HashMap<_, _> = access.sessions().into_iter().map(|s| (s.share_id, s.state)).collect();
    let mut invited = api.engine.invited().await;
    let now = Utc::now().timestamp();
    let guests: Vec<_> = access.list().into_iter().map(|share| {
        let remote = invited.remove(&share.id).unwrap_or_default();
        View {
        status: remote.status,
        accepted_at: remote.accepted_at,
        cloud_last_seen: remote.last_seen,
        access: match share.network.as_str() {
            _ if share.local => "local",
            "tailscale" => "tailscale",
            _ => "headscale",
        },
        live: share.live(now),
        session: sessions.get(&share.id).copied(),
        // The token itself is shown only in the agent's own window.
        share: Share { local_secret: String::new(), ..share },
    }}).collect();
    let budget = api.engine.budget();
    ok("guests", json!({ "live": budget.used, "free_limit": budget.limit, "paid": budget.paid, "budget": budget, "guests": guests }))
}

/// Sends an invitation by e-mail.
pub async fn invite(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    let wanted = parse(&body)?;
    let engine = api.engine.clone();
    // Whoever asked may be gone before it is done.
    let done = tokio::spawn(async move { engine.invite(wanted).await }).await;
    let error = match done {
        Ok(Ok((share, sent))) => return Ok(ok("guest_invited", json!({ "guest": share, "invite_url": sent.invite_url, "mail_sent": sent.mail_sent }))),
        Ok(Err(error)) => error,
        Err(_) => return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, "internal", "")),
    };
    let (status, code) = match &error {
        InviteError::Access(AccessError::Full) => (StatusCode::PAYMENT_REQUIRED, "free_limit"),
        InviteError::Access(_) => (StatusCode::BAD_REQUEST, "invalid_guest"),
        InviteError::TooMany => (StatusCode::TOO_MANY_REQUESTS, "rate_limit"),
        InviteError::Cloud(_) => (StatusCode::SERVICE_UNAVAILABLE, "cloud_unavailable"),
        InviteError::Network(_) => (StatusCode::BAD_GATEWAY, "tailnet_unavailable"),
    };
    Err(fail(status, code, &error.to_string()))
}

pub async fn revoke(State(api): State<Arc<Api>>, Path(id): Path<String>) -> Response {
    match api.engine.revoke(&id) {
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
