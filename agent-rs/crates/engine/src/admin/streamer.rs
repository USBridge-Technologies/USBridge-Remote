//! The program that captures the screen.

use axum::{Json, Router, body::Bytes, extract::{Query, State}, http::StatusCode, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;
use usbridge_agent_admin::types::HostApp;

use super::{Engined, Routes, answers::{done, parse, refuse, told}};
use crate::config::POWER_MODES;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Stream {
    value: String,
    kind: String,
    mode: String,
    channel: String,
    enabled: bool,
    host: String,
    port: u16,
    stream_port: u16,
    pin: String,
    unique_id: String,
}

pub(super) fn streamer() -> Routes {
    #[derive(Deserialize)]
    struct Switch {
        value: bool,
    }
    Router::new()
        .route("/token/streamer-name", get(async |State(e): Engined| Json(json!({ "value": e.streamer.name() }))))
        .route("/token/streamer-running", get(async |State(e): Engined| Json(json!({ "value": e.streamer.running() }))))
        .route("/token/session-active", get(async |State(e): Engined| Json(json!({ "value": e.streamer.in_session() }))))
        .route("/token/entitlement-status", get(async |State(e): Engined| Json(e.streamers())))
        .route("/token/restart-sunshine", post(async |State(e): Engined| told(done(e.restart_streamer().await))))
        .route("/token/set-stream-backend", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.switch_streamer(&to.kind).await))
        }))
        .route("/token/clients", get(async |State(e): Engined| Json(e.streamer.clients().await)))
        .route("/token/unpair", post(async |State(e): Engined, body: Bytes| {
            let who: Stream = parse(&body)?;
            told(done(e.streamer.unpair(&who.unique_id).await))
        }))
        .route("/token/pin", post(async |State(e): Engined, body: Bytes| {
            let who: Stream = parse(&body)?;
            told(done(e.streamer.submit_pin(who.pin.trim()).await))
        }))
        .route("/token/admin-credentials", get(async |State(e): Engined| {
            let (user, pass) = e.streamer.login();
            Json(json!({ "user": user, "pass": pass }))
        }))
        .route("/token/apps", get(async |State(e): Engined| told(e.streamer.apps())).post(async |State(e): Engined, body: Bytes| {
            let list: Vec<HostApp> = parse(&body)?;
            told(e.streamer.set_apps(list).map(|pending| json!({ "pending": pending })))
        }))
        .route("/token/sunshine-port", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(e.streamer_port(to.port).await.map(|c| c.for_window()))
        }))
        .route("/token/sunshine-stream-host", get(async |State(e): Engined| Json(json!({ "value": e.streamer.setting("external_ip") }))))
        .route("/token/sunshine-stream-addr", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(e.streamer_address(&to.host, to.stream_port).await.map(|c| c.for_window()))
        }))
        .route("/token/set-rustshine-webrtc-enabled", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.change_streamer(|c| c.rustshine_webrtc_disabled = !to.enabled).await.map(drop)))
        }))
        .route("/token/set-rustshine-webtransport-enabled", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.change_streamer(|c| c.rustshine_webtransport_disabled = !to.enabled).await.map(drop)))
        }))
        .route("/token/streamer-auto-update", get(async |State(e): Engined| Json(json!({ "value": e.config().auto_update() }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            told(done(e.set_auto_update(value)))
        }))
        .route("/token/streamer-channel", get(async |State(e): Engined, Query(of): Query<Stream>| Json(json!({ "channel": e.channel(&of.kind) }))))
        .route("/token/set-streamer-channel", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.set_channel(&to.kind, &to.channel)))
        }))
        .route("/token/stream-capture-mode", post(async |State(e): Engined, body: Bytes| {
            let of: Stream = parse(&body)?;
            told(e.capture(&of.kind))
        }))
        .route("/token/set-stream-capture-mode", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.set_capture(&to.kind, &to.mode).await))
        }))
        .route("/token/nvenc-two-pass", get(async |State(e): Engined| Json(json!({ "value": e.config().two_pass() }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            told(done(e.change_streamer(|c| c.nvenc_two_pass = Some(value)).await.map(drop)))
        }))
        .route("/token/nvidia-power-mode", get(async |State(e): Engined| Json(json!({ "value": e.config().power_mode() }))).post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            if !POWER_MODES.contains(&to.value.as_str()) {
                return Err(refuse(StatusCode::BAD_REQUEST, "there is no such power mode"));
            }
            told(done(e.change_streamer(|c| c.nvidia_power_mode = to.value).await.map(drop)))
        }))
}
