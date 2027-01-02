//! A browser talks to the USBridge Streamer through the agent, which knows
//! the guests.

use std::{sync::Arc, time::Duration};

use axum::{Extension, body::{Body, Bytes}, extract::{Request, State}, http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header}, response::Response};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use usbridge_agent_admin::types::Caps;
use usbridge_core::crypto;

use super::{Api, guard::{Caller, header as text}, reply::{fail, ok, parse}};
use crate::{Engine, access::{AccessError, State as Let, verify::Signed}};

const ROLE: HeaderName = HeaderName::from_static("x-usbridge-guest-role");
const SHARE: HeaderName = HeaderName::from_static("x-usbridge-guest-share");
const CAPS: HeaderName = HeaderName::from_static("x-usbridge-guest-caps");
const TIME: HeaderName = HeaderName::from_static("x-auth-timestamp");
const SIGNATURE: HeaderName = HeaderName::from_static("x-auth-signature");
const LARGEST: usize = 1 << 20;
/// The answer to an offer waits until the way to the browser is known.
const PATIENCE: Duration = Duration::from_secs(60);

/// Browsers sign only the description itself, as the relay wraps it anew.
fn signed_part(body: &[u8]) -> Vec<u8> {
    #[derive(Deserialize)]
    struct Offer {
        sdp: String,
    }
    serde_json::from_slice::<Offer>(body).ok().filter(|o| !o.sdp.is_empty()).map_or_else(|| body.to_vec(), |o| o.sdp.into_bytes())
}

impl Engine {
    /// Lets an offer through to the streamer. It knows only the owner's key,
    /// so a guest's offer is signed anew and says what they may do.
    pub fn authorize_offer(&self, method: &str, uri: &str, headers: &mut HeaderMap, body: &[u8]) -> Result<(), (StatusCode, &'static str)> {
        for name in [ROLE, SHARE, CAPS] {
            headers.remove(name);
        }
        let config = self.config();
        let (ticket, token) = (text(headers, "x-guest-ticket"), text(headers, "x-access-token-id"));
        if ticket.is_empty() && token.is_empty() {
            // The streamer checks the owner's signature itself.
            return if config.disable_master_key_remote { Err((StatusCode::FORBIDDEN, "master_key_disabled")) } else { Ok(()) };
        }
        let signed = signed_part(body);
        let request = Signed { method, uri, time: text(headers, TIME.as_str()), signature: text(headers, SIGNATURE.as_str()), body: &signed };
        let guest = if token.is_empty() { self.access.verify_guest(&request, ticket) } else { self.access.verify_token(&request, token) };
        let guest = guest.map_err(|error| if matches!(error, AccessError::Ended) { (StatusCode::FORBIDDEN, "share_ended") } else { (StatusCode::UNAUTHORIZED, "guest_auth_failed") })?;
        if !guest.policy.caps.contains(Caps::VIEW) {
            return Err((StatusCode::FORBIDDEN, "not_permitted"));
        }
        match self.access.hello(&guest) {
            Let::Allowed => {}
            Let::Pending => return Err((StatusCode::ACCEPTED, "consent_pending")),
            _ => return Err((StatusCode::FORBIDDEN, "consent_denied")),
        }
        let time = Utc::now().timestamp().to_string();
        let signature = crypto::sign_request(config.master_key.as_bytes(), method, uri, &time, body);
        headers.remove("x-guest-ticket");
        headers.remove("x-access-token-id");
        for (name, value) in [(TIME, time), (SIGNATURE, signature), (ROLE, guest.role), (SHARE, guest.share_id), (CAPS, format!("{:#x}", guest.policy.caps.bits()))] {
            headers.insert(name, HeaderValue::from_str(&value).map_err(|_| (StatusCode::BAD_REQUEST, "invalid_request"))?);
        }
        Ok(())
    }

    /// The owner's offer as the relay has packed it: who sent it has signed the
    /// description alone, and the streamer wants all of it signed. Any other
    /// stays as it is, and the streamer refuses it.
    pub(crate) fn sign_relayed(&self, method: &str, uri: &str, headers: &mut HeaderMap, body: &[u8]) {
        let (key, now) = (self.config().master_key.clone(), Utc::now());
        let signed = signed_part(body);
        let request = Signed { method, uri, time: text(headers, TIME.as_str()), signature: text(headers, SIGNATURE.as_str()), body: &signed };
        if !request.is_recent(now.timestamp()) || !request.by_secret(&key) {
            return;
        }
        let time = now.timestamp().to_string();
        let signature = crypto::sign_request(key.as_bytes(), method, uri, &time, body);
        for (name, value) in [(TIME, time), (SIGNATURE, signature)] {
            headers.insert(name, HeaderValue::try_from(value).expect("digits only"));
        }
    }
}

/// Belongs to one connection, not to the request.
pub(crate) fn is_of_connection(name: &HeaderName) -> bool {
    [header::CONNECTION, header::HOST, header::TRANSFER_ENCODING, header::CONTENT_LENGTH, header::UPGRADE, header::TE, header::TRAILER, header::PROXY_AUTHORIZATION].contains(name) || name == "keep-alive"
}

pub(super) async fn pass(State(api): State<Arc<Api>>, request: Request) -> Response {
    let (mut parts, body) = request.into_parts();
    let Ok(body) = axum::body::to_bytes(body, LARGEST).await else { return fail(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "") };
    let uri = parts.uri.path_and_query().map_or("", |u| u.as_str()).to_owned();
    // The address could be written in another way that means the same.
    let is_offer = parts.uri.path().trim_end_matches('/').eq_ignore_ascii_case("/webrtc/offer");
    if parts.uri.path().contains(['%', '\\']) || parts.uri.path().contains("//") || parts.uri.path().contains("/.") {
        return fail(StatusCode::BAD_REQUEST, "invalid_request", "");
    }
    if is_offer && parts.method == Method::POST {
        if let Err((status, code)) = api.engine.authorize_offer(parts.method.as_str(), &uri, &mut parts.headers, &body) {
            return fail(status, code, "");
        }
    } else {
        for name in [ROLE, SHARE, CAPS] {
            parts.headers.remove(name);
        }
    }
    let Ok((http, base)) = api.engine.streamer.signalling() else { return fail(StatusCode::BAD_GATEWAY, "streamer_not_running", "") };
    let mut out = http.request(parts.method, base + &uri).timeout(PATIENCE).body(body);
    for (name, value) in parts.headers.iter().filter(|(name, _)| !is_of_connection(name)) {
        out = out.header(name, value);
    }
    match out.send().await {
        Ok(answer) => {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = answer.status();
            for (name, value) in answer.headers().iter().filter(|(name, _)| !is_of_connection(name) && !name.as_str().starts_with("access-control-")) {
                response.headers_mut().append(name, value.clone());
            }
            *response.body_mut() = Body::from_stream(answer.bytes_stream());
            response
        }
        Err(error) => fail(StatusCode::BAD_GATEWAY, "streamer_silent", &error.without_url().to_string()),
    }
}

/// A guest cannot sign for the faster way, so the agent does it for them.
pub(super) async fn grant(State(api): State<Arc<Api>>, Extension(Caller(guest)): Extension<Caller>) -> Response {
    let Some(guest) = guest else { return fail(StatusCode::FORBIDDEN, "guest_only", "") };
    let key = api.engine.config().master_key;
    let time = Utc::now().timestamp().to_string();
    let info = async {
        let (http, base) = api.engine.streamer.signalling().ok()?;
        let signature = crypto::sign_request(key.as_bytes(), "GET", "/webtransport/info", &time, b"");
        let answer = http.get(base + "/webtransport/info").header(TIME, &time).header(SIGNATURE, signature).send().await.ok()?;
        answer.error_for_status().ok()?.json::<Value>().await.ok().filter(Value::is_object)
    };
    let Some(mut info) = info.await else { return fail(StatusCode::BAD_GATEWAY, "webtransport_unavailable", "") };
    let caps = format!("{:#x}", guest.policy.caps.bits());
    info["sig"] = crypto::sign_request(key.as_bytes(), "CONNECT", "/webtransport", &time, format!("{}|{}|{caps}", guest.role, guest.share_id).as_bytes()).into();
    info["ts"] = time.into();
    info["role"] = guest.role.into();
    info["caps"] = caps.into();
    info["share"] = guest.share_id.into();
    ok("wt_grant", info)
}

/// A guest's Moonlight pairs.
pub(super) async fn pair(State(api): State<Arc<Api>>, Extension(Caller(guest)): Extension<Caller>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Ask {
        pin: String,
        fingerprint: String,
    }
    let Some(guest) = guest else { return Err(fail(StatusCode::FORBIDDEN, "guest_only", "")) };
    let Ask { pin, fingerprint } = parse(&body)?;
    let (pin, fingerprint) = (pin.trim(), fingerprint.trim().to_lowercase());
    if pin.is_empty() || pin.len() > 16 || fingerprint.len() != 64 || !fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(fail(StatusCode::BAD_REQUEST, "invalid_request", ""));
    }
    api.engine.pair_guest(&guest.share_id, &fingerprint, pin).await.map_err(|error| fail(StatusCode::INTERNAL_SERVER_ERROR, "pairing_failed", &error.to_string()))?;
    api.engine.access.note("moonlight_pair", &guest.share_id, &guest.email);
    Ok(ok("pin_accepted", json!(null)))
}

#[cfg(test)]
mod tests {
    use usbridge_agent_admin::types::Policy;

    use super::*;
    use crate::engine::tests::engine;

    #[test]
    fn a_guests_offer_becomes_the_owners_with_limits() {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine(folder.path());
        let share = engine.create_share("", "Anna", Policy::viewer(), 0, false).unwrap();
        let (time, body) = (Utc::now().timestamp().to_string(), br#"{"type":"offer","sdp":"v=0"}"#);
        let asked = |sdp: &str| {
            let mut headers = HeaderMap::new();
            let signature = crypto::sign_request(share.token().unwrap().as_bytes(), "POST", "/webrtc/offer", &time, sdp.as_bytes());
            let signature2 = crypto::sign_request(share.local_secret.as_bytes(), "POST", "/webrtc/offer", &time, sdp.as_bytes());
            headers.insert(TIME, time.parse().unwrap());
            headers.insert("x-access-token-id", share.id.parse().unwrap());
            headers.insert(CAPS, "0xffff".parse().unwrap());
            (headers, signature, signature2)
        };
        let try_with = |sdp: &str| {
            let (headers, a, b) = asked(sdp);
            [a, b].into_iter().find_map(|signature| {
                let mut headers = headers.clone();
                headers.insert(SIGNATURE, signature.parse().unwrap());
                engine.authorize_offer("POST", "/webrtc/offer", &mut headers, body).ok().map(|()| headers)
            })
        };
        assert!(try_with("v=1").is_none(), "signed for another offer");
        let headers = try_with("v=0").unwrap();
        assert_eq!((text(&headers, CAPS.as_str()), text(&headers, SHARE.as_str())), ("0x3", share.id.as_str()));
        let expected = crypto::sign_request(engine.config().master_key.as_bytes(), "POST", "/webrtc/offer", text(&headers, TIME.as_str()), body);
        assert_eq!(text(&headers, SIGNATURE.as_str()), expected);
        assert!(!headers.contains_key("x-access-token-id"));
        engine.revoke_share("", &share.id).unwrap();
        assert!(try_with("v=0").is_none());

        // The owner's goes as it is, but nobody can call themselves a guest.
        let mut own = HeaderMap::from_iter([(ROLE, HeaderValue::from_static("owner"))]);
        engine.authorize_offer("POST", "/webrtc/offer", &mut own, body).unwrap();
        assert!(own.is_empty());
        engine.set_security("", false, true).unwrap();
        assert_eq!(engine.authorize_offer("POST", "/webrtc/offer", &mut own, body), Err((StatusCode::FORBIDDEN, "master_key_disabled")));
    }
}
