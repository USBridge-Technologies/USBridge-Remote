//! Who may connect, and the PIN.

use axum::{Json, Router, body::Bytes, extract::State, http::StatusCode, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;
use usbridge_agent_admin::types::Policy;

use super::{Engined, Routes, answers::{done, parse, refuse, work}};

#[derive(Default, Deserialize)]
#[serde(default)]
struct Change {
    admin_pin: String,
    id: String,
    label: String,
    policy: Policy,
    expires_in_sec: i64,
    expires_at: i64,
    require_consent: bool,
}

pub(super) fn access() -> Routes {
    #[derive(Deserialize)]
    struct Decision {
        share_id: String,
        allow: bool,
    }
    #[derive(Deserialize)]
    struct Text {
        value: String,
    }
    #[derive(Deserialize)]
    struct NewPin {
        current_pin: String,
        new_pin: String,
    }
    #[derive(Deserialize)]
    struct Options {
        admin_pin: String,
        always_require_pin: bool,
        disable_master_key_remote: bool,
    }
    Router::new()
        .route("/token/guest-pending", get(async |State(e): Engined| Json(e.access.waiting())))
        .route("/token/guest-decide", post(async |State(e): Engined, body: Bytes| {
            let Decision { share_id, allow } = parse(&body)?;
            if e.access.decide(&share_id, allow) { Ok(Json(json!({}))) } else { Err(refuse(StatusCode::CONFLICT, "nobody is waiting for an answer")) }
        }))
        .route("/token/access/list", get(async |State(e): Engined| Json(e.access.list())))
        .route("/token/access/active", get(async |State(e): Engined| Json(e.guests_here())))
        .route("/token/access/budget", get(async |State(e): Engined| Json(e.budget())))
        .route("/token/access/create", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| {
                let share = e.create_share(&c.admin_pin, &c.label, c.policy, c.expires_in_sec, c.require_consent)?;
                Ok(json!({ "token": share.token(), "share": share }))
            }).await
        }))
        .route("/token/access/update", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| e.update_share(&c.admin_pin, &c.id, &c.label, c.policy, c.require_consent, c.expires_at)).await
        }))
        .route("/token/access/revoke", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| done(e.revoke_share(&c.admin_pin, &c.id))).await
        }))
        .route("/token/access/delete", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| done(e.delete_share(&c.admin_pin, &c.id))).await
        }))
        .route("/token/access/kick", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| done(e.kick(&c.admin_pin, &c.id))).await
        }))
        .route("/token/security/status", get(async |State(e): Engined| Json(e.security())))
        .route("/token/security/verify-pin", post(async |State(e): Engined, body: Bytes| {
            let Text { value } = parse(&body)?;
            work(e, move |e| Ok(json!({ "value": e.pin_matches(&value) }))).await
        }))
        .route("/token/security/set-pin", post(async |State(e): Engined, body: Bytes| {
            let NewPin { current_pin, new_pin } = parse(&body)?;
            work(e, move |e| done(e.set_pin(&current_pin, &new_pin))).await
        }))
        .route("/token/security/options", post(async |State(e): Engined, body: Bytes| {
            let o: Options = parse(&body)?;
            work(e, move |e| done(e.set_security(&o.admin_pin, o.always_require_pin, o.disable_master_key_remote))).await
        }))
}
