//! Updates of the agent itself.

use axum::{Json, Router, body::Bytes, extract::State, routing::{get, post}};
use serde::Deserialize;
use serde_json::json;

use super::{Engined, Routes, answers::{done, parse, told}};

/// The agent itself.
pub(super) fn renewal() -> Routes {
    #[derive(Deserialize)]
    struct Channel {
        test: bool,
    }
    #[derive(Deserialize)]
    struct Chosen {
        tag: String,
    }
    Router::new()
        .route("/agent-update/channel", get(async |State(e): Engined| Json(json!({ "test": e.renewal.tests() }))).post(async |State(e): Engined, body: Bytes| {
            let Channel { test } = parse(&body)?;
            told(done(e.renewal.set_tests(test)))
        }))
        .route("/agent-update/check", post(async |State(e): Engined| Json(match e.look_for_agent().await {
            Ok(version) => json!({ "version": version.unwrap_or_default() }),
            Err(error) => json!({ "error": error.to_string() }),
        })))
        .route("/agent-update/install", post(async |State(e): Engined| told(done(e.install_agent()))))
        .route("/agent-update/releases", get(async |State(e): Engined| told(e.agent_releases().await)))
        .route("/agent-update/install-tag", post(async |State(e): Engined, body: Bytes| {
            let Chosen { tag } = parse(&body)?;
            told(done(e.install_agent_release(&tag).await))
        }))
        .route("/agent-update/news", get(async |State(e): Engined| Json(e.news().await)))
        .route("/agent-update/status", get(async |State(e): Engined| Json(e.renewal.state())))
}
