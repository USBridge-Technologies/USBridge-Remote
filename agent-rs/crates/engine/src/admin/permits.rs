//! What the system has to allow.

use axum::{Json, Router, body::Bytes, extract::State, http::StatusCode, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;
use usbridge_agent_host::wifi;

use super::{Engined, Routes, answers::{done, parse, refuse, told}};

/// What the system has to allow. The answer to a request comes when the user
/// has decided.
pub(super) fn permits() -> Routes {
    #[derive(Deserialize)]
    struct Switch {
        value: bool,
    }
    let known = ["accessibility", "screen-recording", "priority", "virtual-display", "one-picture", "firewall"];
    known.into_iter().fold(Router::new(), |routes: Routes, name| {
        routes
            .route(&format!("/perms/{name}"), get(async move |State(e): Engined| {
                let permit = e.permit(name).expect("it is known");
                Json(json!({ "value": e.holds(permit).await }))
            }))
            .route(&format!("/perms/request-{name}"), post(async move |State(e): Engined| {
                let permit = e.permit(name).expect("it is known");
                told(e.ask_for(permit).await.map(|now| json!({ "value": now })))
            }))
    })
        .route("/token/kms-granted", get(async |State(e): Engined| Json(json!({ "value": e.captures_directly().await }))))
        .route("/token/request-kms", post(async |State(e): Engined| {
            let Some(permit) = e.permit("direct-capture") else { return Err(refuse(StatusCode::CONFLICT, "this streamer does not read the graphics card")) };
            told(e.ask_for(permit).await.map(|now| json!({ "value": now })))
        }))
        .route("/token/awdl-disable-supported", get(async || Json(json!({ "value": wifi::IS_THERE }))))
        .route("/token/awdl-disable-enabled", get(async |State(e): Engined| Json(json!({ "value": e.config().disable_awdl_during_streaming }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            told(done(e.keep_wifi_quiet(value).await))
        }))
        .route("/token/gpus", get(async |State(e): Engined| Json(e.gpus().await)))
        .route("/token/nvidia-power-prefs-supported", get(async || Json(json!({ "value": cfg!(not(target_os = "macos")) }))))
}
