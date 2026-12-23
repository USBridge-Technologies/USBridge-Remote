//! Which sound output clients hear.

use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::StatusCode, response::Response};
use serde::Deserialize;
use serde_json::{Value, json};
use usbridge_agent_host::sound::Output;

use super::{Api, reply::{fail, ok, parse}};

pub(super) async fn info(State(api): State<Arc<Api>>) -> Response {
    let output = api.engine.sound_output().await;
    let streaming = output.is_some();
    let Output { id, name } = output.unwrap_or_default();
    ok("audio_info", json!({ "streaming": streaming, "device_path": id, "device_name": name, "muted": false }))
}

pub(super) async fn devices(State(api): State<Arc<Api>>) -> Response {
    let devices: Vec<Value> = api.engine.sound_outputs().await.into_iter().map(|o| json!({ "name": o.name, "path": o.id, "connected": true, "description": o.name })).collect();
    ok("audio_devices", json!({ "count": devices.len(), "devices": devices }))
}

pub(super) async fn start(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        device_path: String,
    }
    let Wanted { device_path } = parse(&body)?;
    match api.engine.listen_to(&device_path).await {
        Ok(()) => Ok(ok("audio_started", ())),
        Err(error) => Err(fail(StatusCode::INTERNAL_SERVER_ERROR, "audio_start_failed", &error.to_string())),
    }
}

pub(super) async fn stop(State(api): State<Arc<Api>>) -> Response {
    match api.engine.listen_to("").await {
        Ok(()) => ok("audio_stopped", ()),
        Err(error) => fail(StatusCode::INTERNAL_SERVER_ERROR, "audio_stop_failed", &error.to_string()),
    }
}
