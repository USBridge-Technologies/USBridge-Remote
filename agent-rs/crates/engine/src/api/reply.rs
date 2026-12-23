//! What every answer to a client looks like.

use axum::{Json, http::StatusCode, response::{IntoResponse, Response}};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub fn ok(message: &str, data: impl Serialize) -> Response {
    let data = serde_json::to_value(data).expect("plain data");
    let mut answer = json!({ "success": true, "message": message });
    if data != Value::Null {
        answer["data"] = data;
    }
    Json(answer).into_response()
}

pub fn fail(status: StatusCode, code: &str, details: &str) -> Response {
    let mut answer = json!({ "success": false, "error": code });
    if !details.is_empty() {
        answer["details"] = details.into();
    }
    (status, Json(answer)).into_response()
}

pub fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|error| fail(StatusCode::BAD_REQUEST, "invalid_request", &error.to_string()))
}
