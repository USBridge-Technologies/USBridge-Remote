//! How a question is read and answered.

use std::{fmt::Display, sync::Arc};

use axum::{Json, body::Bytes, http::StatusCode, response::{IntoResponse, Response}};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;

use crate::{Engine, engine::EngineError};

pub(super) fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

pub(super) fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|error| refuse(StatusCode::BAD_REQUEST, &error.to_string()))
}

/// Files and PINs take their time, so they have threads of their own.
pub(super) async fn work<T: Serialize + Send + 'static>(engine: Arc<Engine>, work: impl FnOnce(&Engine) -> Result<T, EngineError> + Send + 'static) -> Result<Response, Response> {
    let done = tokio::task::spawn_blocking(move || work(&engine)).await;
    match done.map_err(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR, "the agent's engine made a mistake"))? {
        Ok(answer) => Ok(Json(answer).into_response()),
        Err(error) => Err(refuse(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())),
    }
}

/// The same for what waits rather than works.
pub(super) fn told<T: Serialize>(result: Result<T, impl Display>) -> Result<Response, Response> {
    result.map(|answer| Json(answer).into_response()).map_err(|error| refuse(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()))
}

/// What calls that only do something give back.
#[derive(Serialize)]
pub(super) struct Done {}

pub(super) fn done<E>(result: Result<(), E>) -> Result<Done, E> {
    result.map(|()| Done {})
}
