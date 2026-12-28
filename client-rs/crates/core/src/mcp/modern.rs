//! The protocol since its revision of July 2026: no greeting, every request says
//! by itself what it speaks. Skills are only for assistants that speak it.
//! Machines need not know: what they answer is completed here.

use axum::http::{HeaderMap, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

use super::skill;

const VERSION: &str = "2026-07-28";

/// An error of the protocol, with what HTTP calls it.
pub struct Refusal(pub StatusCode, pub Value);

fn refusal(code: i32, message: String) -> Refusal {
    Refusal(StatusCode::BAD_REQUEST, json!({ "code": code, "message": message }))
}

fn version(request: &Value) -> Option<&str> {
    request["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str()
}

/// Whether a request is of this kind. What is said twice, in it and in the
/// headers, has to be the same.
pub fn check(headers: &HeaderMap, request: &Value) -> Result<bool, Refusal> {
    let Some(version) = version(request) else { return Ok(false) };
    let params = &request["params"];
    let method = request["method"].as_str().unwrap_or_default();
    let name = match method {
        "tools/call" | "prompts/get" => params["name"].as_str(),
        "resources/read" => params["uri"].as_str(),
        _ => None,
    };
    for (header, meant) in [("mcp-protocol-version", Some(version)), ("mcp-method", Some(method)), ("mcp-name", name)] {
        let Some(meant) = meant else { continue };
        let said = headers.get(header).and_then(|h| h.to_str().ok()).unwrap_or_default().trim();
        let plain = said.strip_prefix("=?base64?").and_then(|s| s.strip_suffix("?=")).and_then(|s| STANDARD.decode(s).ok());
        if plain.as_deref().unwrap_or(said.as_bytes()) != meant.as_bytes() {
            return Err(refusal(-32020, format!("Header mismatch: {header} is {said:?}, the body says {meant:?}")));
        }
    }
    if version != VERSION {
        let mut refusal = refusal(-32022, "Unsupported protocol version".into());
        refusal.1["data"] = json!({ "supported": [VERSION], "requested": version });
        return Err(refusal);
    }
    Ok(true)
}

/// What is answered without the machine: what there is here, and skills. `is_ours`
/// is whether the tools they are about can be used.
pub fn answer(request: &Value, is_ours: bool, how: &str) -> Option<Result<Value, Refusal>> {
    let uri = &request["params"]["uri"];
    Some(match request["method"].as_str()? {
        "server/discover" => {
            let mut result = json!({
                "supportedVersions": [VERSION],
                "capabilities": { "tools": {}, "resources": {}, "extensions": { skill::EXTENSION: {} } },
                "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "usbridge", "version": env!("CARGO_PKG_VERSION") } },
            });
            if is_ours {
                result["instructions"] = how.into();
            }
            Ok(result)
        }
        "skills/list" => Ok(json!({ "skills": if is_ours { vec![skill::entry()] } else { Vec::new() } })),
        "skills/get" if is_ours && skill::is_it(uri) => Ok(json!({ "skill": skill::entry() })),
        "skills/get" => Err(refusal(-32602, format!("there is no skill {uri}"))),
        _ => return None,
    })
}

/// Adds what every answer has since then, and says how HTTP calls it.
pub fn completed(method: &str, answer: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let Ok(mut answer) = serde_json::from_slice::<Value>(&answer) else { return (StatusCode::OK, answer) };
    let status = match answer["error"]["code"].as_i64() {
        Some(-32601) => StatusCode::NOT_FOUND,
        Some(-32602 | -32600) => StatusCode::BAD_REQUEST,
        _ => StatusCode::OK,
    };
    if let Some(result) = answer["result"].as_object_mut() {
        result.entry("resultType").or_insert("complete".into());
        // Another machine may answer next time.
        if method != "tools/call" {
            result.entry("ttlMs").or_insert(0.into());
            result.entry("cacheScope").or_insert("private".into());
        }
    }
    (status, answer.to_string().into_bytes())
}
