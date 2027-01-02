//! `/api/auth/sync`: how a client says hello. It may hold a PIN and a
//! Tailscale key, so it is encrypted with the client's token.

use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::{HeaderMap, StatusCode}, response::Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use usbridge_agent_admin::types::Caps;
use usbridge_core::crypto::{self, Sealed};

use super::{Api, guard::header, reply::{fail, ok, parse}};
use crate::access;

const SKEW: u64 = 120;

#[derive(Deserialize)]
struct Envelope {
    payload: String,
    iv: String,
    timestamp: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Hello {
    moonlight_pin: String,
    /// The hash of the client's certificate, and what its device is called.
    moonlight_client: String,
    device: String,
    tailscale_key: String,
    /// To sign in without a key: the client then opens the page.
    tailscale_register: bool,
    hostname: String,
}

#[derive(Serialize)]
struct Answer {
    #[serde(skip_serializing_if = "Option::is_none")]
    tailscale_status: Option<super::tailnet::Status>,
    sunshine_status: &'static str,
    raw_hid_supported: bool,
    access_caps: Caps,
}

fn open(envelope: Envelope, secret: &str) -> Result<Hello, Response> {
    let sealed = Sealed { ciphertext: envelope.payload, nonce: envelope.iv };
    let text = crypto::open(&crypto::derive_agent_key(secret.as_bytes()), &sealed).map_err(|_| fail(StatusCode::UNAUTHORIZED, "decrypt_failed", ""))?;
    parse(&text)
}

pub async fn sync(State(api): State<Arc<Api>>, headers: HeaderMap, body: Bytes) -> Result<Response, Response> {
    let envelope: Envelope = parse(&body)?;
    if Utc::now().timestamp().abs_diff(envelope.timestamp) > SKEW {
        return Err(fail(StatusCode::UNAUTHORIZED, "timestamp_expired", ""));
    }
    let raw_pen = api.engine.streamer.takes_raw_pen();
    let id = header(&headers, "x-access-token-id");
    if !id.is_empty() {
        return guest(&api, envelope, id, raw_pen);
    }
    let config = api.engine.config();
    if config.disable_master_key_remote {
        return Err(fail(StatusCode::FORBIDDEN, "master_key_disabled", ""));
    }
    let hello = open(envelope, &config.master_key)?;
    tracing::info!(target: "api", client = hello.hostname, "a client says hello");
    let sunshine_status = match hello.moonlight_pin.trim() {
        "" => "no_pin",
        pin => match api.engine.streamer.submit_pin(pin).await {
            Ok(()) => "pin_accepted",
            Err(error) => {
                tracing::warn!(target: "api", %error, "the streamer did not take the PIN");
                "pin_relay_failed"
            }
        },
    };
    if !hello.moonlight_client.is_empty() && !hello.device.is_empty() {
        api.engine.streamer.introduce(&hello.moonlight_client, &hello.device, sunshine_status == "pin_accepted");
    }
    if (hello.tailscale_register || !hello.tailscale_key.trim().is_empty())
        && let Err(error) = api.engine.join_tailnet(&hello.tailscale_key, &hello.hostname).await
    {
        tracing::warn!(target: "api", %error, "no Tailscale for this client");
    }
    Ok(ok("sync_ok", Answer { tailscale_status: Some(api.engine.tailnet.shown().into()), sunshine_status, raw_hid_supported: raw_pen, access_caps: Caps::from_bits_retain(u32::MAX) }))
}

/// Somebody with a token of their own: no PIN of theirs goes to the streamer
/// this way, as it would pair a client without limits.
fn guest(api: &Api, envelope: Envelope, id: &str, raw_pen: bool) -> Result<Response, Response> {
    let refuse = |status, code| Err(fail(status, code, ""));
    let access = &api.engine.access;
    let Some(share) = access.get(id).filter(|s| s.local && !s.local_secret.is_empty()) else { return refuse(StatusCode::UNAUTHORIZED, "guest_auth_failed") };
    open(envelope, &share.local_secret)?;
    if !share.live(Utc::now().timestamp()) {
        return refuse(StatusCode::FORBIDDEN, "share_ended");
    }
    if access.hello(&(&share).into()) != access::State::Allowed {
        return refuse(StatusCode::FORBIDDEN, "consent_required");
    }
    let access_caps = share.rights().caps;
    Ok(ok("sync_ok", Answer { tailscale_status: None, sunshine_status: "no_pin", raw_hid_supported: raw_pen && access_caps.contains(Caps::PEN), access_caps }))
}
