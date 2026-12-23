//! For the client's benchmark. It is the owner's alone.

use std::{sync::Arc, time::{Instant, SystemTime, UNIX_EPOCH}};

use axum::{Json, body::Bytes, extract::State, http::StatusCode, response::{IntoResponse, Response}};
use serde::Deserialize;
use serde_json::json;
use usbridge_agent_host::load;

use super::{Api, reply::{fail, ok, parse}};
use crate::engine::EngineError;

fn failed(code: &str, error: &EngineError) -> Response {
    tracing::warn!(target: "bench", code, %error);
    fail(StatusCode::INTERNAL_SERVER_ERROR, code, &error.to_string())
}

/// The clock the picture shows. As short as can be: the client measures how
/// long it takes.
pub(super) async fn time() -> Response {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    Json(json!({ "us": now.as_micros() as u64 })).into_response()
}

pub(super) async fn status(State(api): State<Arc<Api>>) -> Response {
    ok("bench_status", api.engine.bench_status().await)
}

pub(super) async fn monitor(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    #[serde(default)]
    #[derive(Default)]
    struct Wanted {
        monitor: String,
        defer_restart: bool,
    }
    let wanted: Wanted = parse(&body)?;
    api.engine.bench_monitor(&wanted.monitor, wanted.defer_restart).await.map_err(|e| fail(StatusCode::BAD_REQUEST, "bench_monitor_failed", &e.to_string()))?;
    Ok(ok("bench_monitor", json!({ "monitor": wanted.monitor })))
}

pub(super) async fn backend(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        kind: String,
    }
    let Wanted { kind } = parse(&body)?;
    let start = Instant::now();
    let switched = api.engine.bench_streamer(&kind).await.map_err(|e| failed("bench_backend_failed", &e))?;
    Ok(ok("bench_backend", json!({
        "active_backend": api.engine.streamer.kind().id(),
        "switch_ms": start.elapsed().as_millis() as u64,
        "stopped": switched.stopped.map(|k| k.id()).unwrap_or_default(),
        "stop_ms": switched.stop.as_millis() as u64,
        "start_ms": switched.start.as_millis() as u64,
    })))
}

/// There is nothing to fetch: the agent draws the picture itself.
pub(super) async fn prepare() -> Response {
    ok("bench_prepare", json!({ "ready": true, "content_path": "" }))
}

pub(super) async fn start(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Wanted {
        fps: u32,
    }
    // Older clients send nothing.
    let Wanted { fps } = serde_json::from_slice(&body).unwrap_or_default();
    let shown = api.engine.bench_picture(fps).await.map_err(|e| failed("bench_video_failed", &e))?;
    Ok(ok("bench_video_started", shown))
}

pub(super) async fn stop(State(api): State<Arc<Api>>) -> Response {
    api.engine.bench_picture_stops().await;
    ok("bench_video_stopped", ())
}

pub(super) async fn start_load(State(api): State<Arc<Api>>) -> Response {
    api.engine.bench_load();
    ok("bench_load_started", json!({ "interval_ms": load::OFTEN.as_millis() as u64 }))
}

pub(super) async fn stop_load(State(api): State<Arc<Api>>) -> Response {
    ok("bench_load", match api.engine.bench_load_stops().await {
        Ok(samples) => json!({ "samples": samples }),
        Err(error) => json!({ "samples": [], "error": error.to_string() }),
    })
}
