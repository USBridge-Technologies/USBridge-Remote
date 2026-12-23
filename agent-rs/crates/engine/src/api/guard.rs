//! Lets in the owner and guests, each to what they may do. What is not
//! listed here is the owner's alone.

use std::{net::{IpAddr, Ipv4Addr}, sync::Arc, time::Instant};

use axum::{body::{Body, Bytes, to_bytes}, extract::{Request, State}, http::{HeaderMap, Method, StatusCode}, middleware::Next, response::Response};
use chrono::Utc;
use usbridge_agent_admin::types::Caps;

use super::{Api, device::Batch, limit::Pace, reply::fail};
use crate::{Engine, access::{self, AccessError, Principal, verify::Signed}, serve::Peer};

/// A body is read whole to check its signature.
const LARGEST: usize = 8 << 20;

/// Who asks: a guest, or the owner.
#[derive(Debug, Clone)]
pub struct Caller(pub Option<Principal>);

impl Caller {
    /// A connection can outlive what it was opened with.
    pub fn still_may(&self, engine: &Engine, caps: Caps) -> bool {
        self.0.as_ref().is_none_or(|guest| engine.access.still_may(guest, caps))
    }
}

/// What a guest needs for a request.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Needs {
    /// Only to be known: this is how a guest asks to be let in.
    Nothing,
    All(Caps),
    Any(Caps),
}

fn needs(method: &Method, path: &str, body: &[u8]) -> Option<Needs> {
    let all = |caps| Some(Needs::All(caps));
    let path = path.strip_prefix("/api/")?;
    match path {
        "guest/hello" | "guest/me" => Some(Needs::Nothing),
        "status" | "service/status" | "screen" | "device/info" | "device/status" => all(Caps::VIEW),
        "video/info" | "video/devices" | "video/session_start" | "video/session_end" => all(Caps::VIEW),
        // The streamer limits the certificate to the rights.
        "guest/wt-grant" | "guest/moonlight-pair" => all(Caps::VIEW),
        // Nothing but empty lists here; only a KVM has them.
        "scripts/list" | "scripts/status" | "storage/status" | "usb/passthrough/status" => all(Caps::VIEW),
        "pcpanel/leds" if method == Method::GET => all(Caps::VIEW),
        "audio/info" | "audio/devices" => all(Caps::AUDIO),
        "keyboard" | "keyboard/layout" | "keyboard/text_mode" | "mouse" | "mouse/ws" => all(Caps::INPUT),
        // Which way it goes is watched message by message.
        "clipboard/ws" => Some(Needs::Any(Caps::CLIPBOARD_IN | Caps::CLIPBOARD_OUT)),
        "usb/passthrough/install" | "device/stop" => all(Caps::USB),
        // The broker checks each device against the guest's rules.
        "usb/passthrough/session" => Some(Needs::Any(Caps::USB | Caps::PEN | Caps::GAMEPAD)),
        "usb/passthrough/browser-session" => all(Caps::GAMEPAD),
        "usb/passthrough/browser-pen-session" => all(Caps::PEN),
        "device/start" => all(devices(body).unwrap_or(Caps::USB)),
        "drives/local" | "iso/space" | "iso/upload" | "backup/get_snapshots" => all(Caps::DISKS),
        "video/virtual_displays" => all(Caps::DISPLAY),
        "video/monitors/enabled" => all(Caps::DISPLAY_EXCLUSIVE),
        "video/monitors/primary" => all(Caps::DISPLAY_MAIN),
        "video/set_device" | "video/fec" | "video/source" => all(Caps::VIDEO_SETTINGS),
        _ if path.starts_with("clipboard/blob/") => all(if method == Method::PUT { Caps::CLIPBOARD_IN } else { Caps::CLIPBOARD_OUT }),
        _ if path.starts_with("video/virtual_displays/") => all(if path.ends_with("/primary") { Caps::DISPLAY_MAIN } else { Caps::DISPLAY }),
        _ => None,
    }
}

/// Each kind of device has a right of its own.
fn devices(body: &[u8]) -> Option<Caps> {
    Batch::read(body).ok()?.devices.iter().map(|d| right_for(&d.device)).reduce(|a, b| a | b)
}

pub fn right_for(device: &str) -> Caps {
    match device.trim().to_lowercase().as_str() {
        "keyboard" | "mouse" => Caps::INPUT,
        "gamepad" => Caps::GAMEPAD,
        "tablet" | "pen" | "wacom" => Caps::PEN,
        "drive" | "mtp" => Caps::DISKS,
        _ => Caps::USB,
    }
}

fn pace(path: &str) -> Pace {
    match path {
        "/api/auth/sync" => Pace::Entry,
        "/api/moonlight/pin" => Pace::Pin,
        _ if ["/api/keyboard", "/api/mouse", "/api/clipboard"].iter().any(|p| path.starts_with(p)) => Pace::Realtime,
        _ => Pace::Usual,
    }
}

/// Go through without a signature: the first two tell nothing to others and
/// the last is encrypted.
fn is_open(path: &str) -> bool {
    matches!(path, "/api/healthz" | "/api/auth/qr/link" | "/api/auth/sync")
}

pub fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().trim()
}

/// Only a proxy on this computer is believed about whom it speaks for.
pub fn address(request: &Request) -> IpAddr {
    let peer = request.extensions().get::<Peer>().map_or(IpAddr::from(Ipv4Addr::UNSPECIFIED), |p| p.0);
    let told = || header(request.headers(), "x-forwarded-for").split(',').next()?.trim().parse().ok();
    if peer.is_loopback() { told().unwrap_or(peer) } else { peer }
}

fn refuse(code: &str) -> Response {
    fail(StatusCode::FORBIDDEN, code, "")
}

impl Api {
    /// A guest, or nobody for the owner.
    fn who(&self, headers: &HeaderMap, method: &Method, uri: &str, body: &[u8], from: IpAddr) -> Result<Option<Principal>, Response> {
        let request = Signed { method: method.as_str(), uri, time: header(headers, "x-auth-timestamp"), signature: header(headers, "x-auth-signature"), body };
        let access = &self.engine.access;
        let (ticket, token) = (header(headers, "x-guest-ticket"), header(headers, "x-access-token-id"));
        if !ticket.is_empty() || !token.is_empty() {
            let guest = if ticket.is_empty() { access.verify_token(&request, token) } else { access.verify_guest(&request, ticket) };
            return guest.map(Some).map_err(|error| {
                tracing::warn!(target: "api", %from, uri, %error, "a guest was turned away");
                access.note("auth_failed", token, &format!("{from} {uri}"));
                fail(if matches!(error, AccessError::Ended) { StatusCode::FORBIDDEN } else { StatusCode::UNAUTHORIZED }, "guest_auth_failed", "")
            });
        }
        let config = self.engine.config();
        if config.disable_master_key_remote {
            return Err(refuse("master_key_disabled"));
        }
        let why = if request.signature.is_empty() {
            "Unauthorized: signature required"
        } else if !request.is_recent(Utc::now().timestamp()) {
            "Unauthorized: timestamp expired"
        } else if !request.by_secret(&config.master_key) {
            "Unauthorized: invalid signature"
        } else {
            return Ok(None);
        };
        tracing::warn!(target: "api", %from, uri, why);
        Err(fail(StatusCode::UNAUTHORIZED, why, ""))
    }

    fn may(&self, guest: &Principal, method: &Method, path: &str, body: &[u8]) -> Result<(), Response> {
        let access = &self.engine.access;
        let caps = guest.policy.caps;
        let allowed = match needs(method, path, body) {
            Some(Needs::Nothing) => return Ok(()),
            Some(Needs::All(needed)) => caps.contains(needed),
            Some(Needs::Any(needed)) => caps.intersects(needed),
            None => false,
        };
        if !allowed {
            access.note("denied_cap", &guest.share_id, &format!("{method} {path}"));
            return Err(refuse("not_permitted"));
        }
        // The app of somebody invited asks to be let in by itself.
        if access.allowed(guest) || (guest.local && access.hello(guest) == access::State::Allowed) { Ok(()) } else { Err(refuse("consent_required")) }
    }
}

pub async fn guard(State(api): State<Arc<Api>>, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    if !path.starts_with("/api/") {
        return next.run(request).await;
    }
    let from = address(&request);
    if !api.limiter.allows(pace(&path), from, Instant::now()) {
        return fail(StatusCode::TOO_MANY_REQUESTS, "rate_limit", "too many requests");
    }
    if is_open(&path) {
        return next.run(request).await;
    }
    let (mut parts, stream) = request.into_parts();
    // Too large to be signed: it is read by whoever it is for.
    let (body, stream) = if path.starts_with("/api/clipboard/blob/") {
        (Bytes::new(), stream)
    } else {
        let Ok(body) = to_bytes(stream, LARGEST).await else { return fail(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "") };
        (body.clone(), Body::from(body))
    };
    let uri = parts.uri.path_and_query().map_or("", |u| u.as_str());
    let known = api.who(&parts.headers, &parts.method, uri, &body, from).and_then(|guest| match &guest {
        Some(principal) => api.may(principal, &parts.method, &path, &body).map(|()| guest),
        None => Ok(guest),
    });
    match known {
        Ok(guest) => {
            parts.extensions.insert(Caller(guest));
            next.run(Request::from_parts(parts, stream)).await
        }
        Err(refusal) => refusal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(path: &str) -> Option<Needs> {
        needs(&Method::GET, path, b"")
    }

    #[test]
    fn what_is_not_listed_is_the_owners() {
        for path in ["/api/guests", "/api/moonlight/pin", "/api/service/stop", "/api/mcp", "/api/status/", "/api//status", "/webrtc/kick", "/api/anything/new"] {
            assert_eq!(get(path), None, "{path}");
        }
        assert_eq!(needs(&Method::POST, "/api/pcpanel/leds", b""), None);
        assert_eq!(get("/api/pcpanel/leds"), Some(Needs::All(Caps::VIEW)));
    }

    #[test]
    fn devices_need_the_right_of_each_kind() {
        let start = |body: &str| needs(&Method::POST, "/api/device/start", body.as_bytes());
        assert_eq!(start(r#"{"devices":[{"device":"Keyboard"},{"device":"wacom"}]}"#), Some(Needs::All(Caps::INPUT | Caps::PEN)));
        assert_eq!(start(r#"{"devices":[{"device":"drive"}]}"#), Some(Needs::All(Caps::DISKS)));
        for odd in ["", "[]", r#"{"devices":[]}"#, r#"{"devices":[{}]}"#] {
            assert_eq!(start(odd), Some(Needs::All(Caps::USB)), "{odd}");
        }
    }

    #[test]
    fn only_a_proxy_here_may_speak_for_others() {
        let from = |peer: [u8; 4]| {
            let mut request = Request::builder().header("x-forwarded-for", "9.9.9.9, 1.1.1.1").body(Body::empty()).unwrap();
            request.extensions_mut().insert(Peer(peer.into()));
            address(&request)
        };
        assert_eq!(from([127, 0, 0, 1]), IpAddr::from([9, 9, 9, 9]));
        assert_eq!(from([10, 0, 0, 7]), IpAddr::from([10, 0, 0, 7]));
    }
}
