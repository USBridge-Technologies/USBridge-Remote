//! The API clients use, over the network.

mod audio;
mod bench;
pub(crate) mod bridge;
pub(crate) mod browser;
pub(crate) mod clipboard;
pub(crate) mod device;
mod guard;
mod guests;
mod input;
mod limit;
mod mcp;
mod reply;
mod sync;
mod tailnet;
mod usb;
mod video;
mod web;

use std::{sync::Arc, time::Duration};

use axum::{Router, body::Bytes, extract::{DefaultBodyLimit, Request, State}, http::{HeaderMap, HeaderValue, Method, StatusCode, header::{self, HOST, ORIGIN}}, middleware::{self, Next}, response::{IntoResponse, Response}, routing::{any, delete, get, post}};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Engine, serve::Peer};
use guard::guard;
use limit::Limiter;
use reply::{fail, ok, parse};

struct Api {
    engine: Arc<Engine>,
    limiter: Limiter,
}

pub fn router(engine: Arc<Engine>) -> Router {
    let api = Arc::new(Api { engine, limiter: Limiter::default() });
    Router::new()
        .route("/api/healthz", any(health))
        .route("/api/auth/qr/link", get(link))
        .route("/api/auth/sync", post(sync::sync))
        .route("/api/moonlight/pin", post(pin))
        .route("/api/status", any(status))
        .route("/api/service/status", any(status))
        .route("/api/service/start", any(async || ok("service_started", ())))
        .route("/api/service/stop", any(device::service_stop))
        .route("/api/service/restart", any(device::service_restart))
        .route("/api/device/start", post(device::start))
        .route("/api/device/stop", any(device::stop))
        .route("/api/device/info", any(device::info))
        .route("/api/device/status", any(device::status))
        .route("/api/host/metrics", get(device::metrics))
        .route("/api/keyboard", post(input::keyboard))
        .route("/api/keyboard/layout", get(input::layout).post(input::layout))
        .route("/api/keyboard/text_mode", get(usb::text_mode).post(usb::text_mode))
        .route("/api/mouse", post(input::mouse))
        .route("/api/mcp", post(mcp::answer))
        .route("/api/usb/passthrough/status", any(usb::status))
        .route("/api/usb/passthrough/install", post(usb::install))
        .route("/api/usb/passthrough/session", post(usb::session))
        .route("/api/usb/passthrough/browser-session", post(usb::browser_gamepad))
        .route("/api/usb/passthrough/browser-pen-session", post(usb::browser_tablet))
        .route("/api/mouse/ws", get(input::mouse_socket))
        .route("/api/clipboard/ws", get(clipboard::socket))
        .route("/api/clipboard/blob/{id}", get(clipboard::get).put(clipboard::put).layer(DefaultBodyLimit::disable()))
        .route("/api/auth/tailscale/status", any(tailnet::status))
        .route("/api/auth/tailscale/register", post(tailnet::register))
        .route("/api/guests", get(guests::list).post(guests::invite))
        .route("/api/guests/{id}", delete(guests::revoke))
        .route("/api/guests/{id}/decide", post(guests::decide))
        .route("/api/guests/{id}/end", post(guests::end))
        .route("/api/guest/hello", post(guests::hello))
        .route("/api/guest/me", get(guests::me))
        .route("/api/guest/wt-grant", post(browser::grant))
        .route("/api/guest/moonlight-pair", post(browser::pair))
        .route("/webrtc/{*path}", any(browser::pass))
        .route("/webtransport/info", get(browser::pass))
        .merge(picture_and_sound())
        .merge(only_a_kvm_has())
        .fallback(web::page)
        .layer(middleware::from_fn_with_state(api.clone(), guard))
        .layer(middleware::from_fn(cors))
        .with_state(api)
}

/// A change may restart the streamer: that must not stop halfway when the
/// client does not wait for it.
fn picture_and_sound() -> Router<Arc<Api>> {
    let whole = async |request: Request, next: Next| tokio::spawn(next.run(request)).await.unwrap_or_else(|_| fail(StatusCode::INTERNAL_SERVER_ERROR, "internal", ""));
    Router::new()
        .route("/api/screen", get(video::screen))
        .route("/api/devices", get(video::plugged_in))
        .route("/api/video/info", get(video::info))
        .route("/api/video/devices", get(video::devices))
        .route("/api/video/set_device", post(video::set_device))
        .route("/api/video/fec", post(video::set_fec))
        .route("/api/video/source", post(video::set_source))
        .route("/api/video/monitors/enabled", post(video::set_enabled))
        .route("/api/video/monitors/primary", post(video::set_primary))
        .route("/api/video/session_start", any(video::session_starts))
        .route("/api/video/session_end", any(video::session_ends))
        .route("/api/video/virtual_displays", post(video::make))
        .route("/api/video/virtual_displays/{id}", delete(video::remove))
        .route("/api/video/virtual_displays/{id}/primary", post(video::make_primary))
        .route("/api/audio/info", get(audio::info))
        .route("/api/audio/devices", get(audio::devices))
        .route("/api/audio/start", post(audio::start))
        .route("/api/audio/stop", any(audio::stop))
        .route("/api/bench/time", get(bench::time))
        .route("/api/bench/status", get(bench::status))
        .route("/api/bench/monitor", post(bench::monitor))
        .route("/api/bench/backend", post(bench::backend))
        .route("/api/bench/prepare", post(bench::prepare))
        .route("/api/bench/video/start", post(bench::start))
        .route("/api/bench/video/stop", post(bench::stop))
        .route("/api/bench/load/start", post(bench::start_load))
        .route("/api/bench/load/stop", post(bench::stop_load))
        .layer(middleware::from_fn(whole))
}

/// Clients ask every machine for these.
fn only_a_kvm_has() -> Router<Arc<Api>> {
    let nothing = |name: &'static str, data: Value| any(async move || ok(name, data));
    let empty = json!({ "total": 0, "used": 0, "free": 0, "percent": 0, "total_human": "0", "used_human": "0", "free_human": "0", "mounted": false });
    Router::new()
        .route("/api/drives/local", nothing("local_drives", json!({ "drives": [], "count": 0, "paths": [] })))
        .route("/api/iso/space", nothing("iso_space", json!({ "total_space": 0, "used_space": 0, "available_space": 0, "total_space_gb": "0", "used_space_gb": "0", "available_gb": "0", "used_percent": 0, "iso_directory": "" })))
        .route("/api/backup/get_snapshots", nothing("snapshots", json!({ "count": 0, "total": 0, "snapshots": [] })))
        .route("/api/storage/status", nothing("storage_status", json!({ "sdcard": empty, "emmc": empty })))
        .route("/api/scripts/list", nothing("scripts", json!([])))
        .route("/api/scripts/status", nothing("script_status", json!([])))
        .route("/api/pcpanel/leds", nothing("leds", json!({ "power": false, "hdd": false })))
        .route("/api/pcpanel/button", nothing("button", Value::Null))
}

/// The web client may be served from anywhere: what counts is the signature,
/// not the page.
async fn cors(request: Request, next: Next) -> Response {
    let origin = request.headers().get(ORIGIN).cloned().unwrap_or(HeaderValue::from_static("*"));
    let private = request.headers().contains_key("access-control-request-private-network");
    let mut response = if request.method() == Method::OPTIONS { StatusCode::NO_CONTENT.into_response() } else { next.run(request).await };
    let headers = response.headers_mut();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, DELETE, OPTIONS"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("Content-Type, X-Auth-Signature, X-Auth-Timestamp, X-Guest-Ticket, X-Access-Token-ID, X-USBridge-Video-Trace"));
    headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    if private {
        headers.insert("access-control-allow-private-network", HeaderValue::from_static("true"));
    }
    response
}

async fn health() -> Response {
    ok("OK", json!({ "status": "ok", "timestamp": Utc::now().timestamp() }))
}

/// A page in a browser here must not get the token, whatever name it made
/// point to this computer.
fn is_this_computer(peer: Option<&Peer>, headers: &HeaderMap) -> bool {
    let host = guard::header(headers, HOST.as_str());
    let name = host.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(host, |(name, _)| name);
    peer.is_some_and(|p| p.0.is_loopback()) && !headers.contains_key(ORIGIN) && matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

/// The pairing link, for the agent's window on this computer.
async fn link(State(api): State<Arc<Api>>, request: Request) -> Response {
    if !is_this_computer(request.extensions().get(), request.headers()) {
        return fail(StatusCode::FORBIDDEN, "loopback_only", "");
    }
    ok("qr_link", json!({ "link": api.engine.pairing_link(), "master_key": api.engine.config().master_key }))
}

/// The owner's client pairs with the streamer.
async fn pin(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Pin {
        pin: String,
    }
    let Pin { pin } = parse(&body)?;
    match pin.trim() {
        "" => Err(fail(StatusCode::BAD_REQUEST, "missing_pin", "")),
        pin => match api.engine.streamer.submit_pin(pin).await {
            Ok(()) => Ok(ok("pin_accepted", ())),
            Err(error) => Err(fail(StatusCode::INTERNAL_SERVER_ERROR, "sunshine_pin_failed", &error.to_string())),
        },
    }
}

/// The names Go has for systems, which clients know.
fn system() -> &'static str {
    if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS }
}

/// `1h2m3s`, as Go writes it.
fn duration(time: Duration) -> String {
    let seconds = time.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m{s}s"),
        (h, m, s) => format!("{h}h{m}m{s}s"),
    }
}

async fn status(State(api): State<Arc<Api>>) -> Response {
    let now = Utc::now();
    ok("status", json!({
        "service": { "status": "running", "timestamp": now, "uptime": duration(api.engine.uptime()) },
        "timestamp": now,
        "os": system(),
        "streamer": api.engine.streamer.name(),
        "agent_protocol": api.engine.protocol(),
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{connect_async, tungstenite::{Message, client::IntoClientRequest}};
    use usbridge_agent_admin::types::{Caps, Policy};
    use usbridge_agent_host::input::{Input, Notes};
    use usbridge_core::{api::{AgentClient, ApiError, Capability, types::SyncRequest}, crypto};

    use super::*;
    use crate::{engine::{Desk, tests::{engine, engine_with}}, serve};

    /// The engine with its API, at an address of its own.
    async fn start(folder: &std::path::Path) -> (Arc<Engine>, String) {
        let engine = engine(folder);
        tokio::spawn(serve::api(engine.clone()));
        let bound = engine.bound().wait_for(Option::is_some).await.unwrap().unwrap();
        (engine, bound.to_string())
    }

    #[tokio::test]
    async fn the_owners_client_gets_in_with_the_key_only() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, host) = start(folder.path()).await;
        let owner = AgentClient::new(&host, &engine.config().master_key);
        owner.ping().await.unwrap();
        owner.sync(&SyncRequest::default()).await.unwrap();
        assert!(owner.scripts().await.unwrap().is_empty());
        assert_eq!(owner.guests().await.unwrap().free_limit, 1);
        let metrics = owner.metrics().await.unwrap();
        assert!(metrics.mem_total > metrics.mem_used && metrics.uptime_sec > 0);
        let stranger = AgentClient::new(&host, "wrong");
        assert!(matches!(stranger.scripts().await, Err(ApiError::Unauthorized)));
        assert!(matches!(stranger.sync(&SyncRequest::default()).await, Err(ApiError::Unauthorized)));
        // A new key counts at once.
        engine.regenerate_key().await.unwrap();
        assert!(matches!(owner.scripts().await, Err(ApiError::Unauthorized)));
    }

    #[tokio::test]
    async fn an_owners_offer_over_the_relay_is_signed_for_the_streamer() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, _) = start(folder.path()).await;
        let key = engine.config().master_key;
        let body = br#"{"type":"offer","request_id":"1","sdp":"v=0","codec":"h264"}"#;
        let time = (chrono::Utc::now().timestamp() - 20).to_string();
        let signed = |secret: &str, time: &str| {
            let signature = crypto::sign_request(secret.as_bytes(), "POST", "/webrtc/offer", time, b"v=0");
            let mut headers: axum::http::HeaderMap = [("x-auth-timestamp", time), ("x-auth-signature", &signature)].into_iter().map(|(n, v)| (n.parse().unwrap(), v.parse().unwrap())).collect::<axum::http::HeaderMap>();
            engine.sign_relayed("POST", "/webrtc/offer", &mut headers, body);
            let text = |name: &str| headers[name].to_str().unwrap().to_owned();
            let all = crypto::sign_request(key.as_bytes(), "POST", "/webrtc/offer", &text("x-auth-timestamp"), body);
            all == text("x-auth-signature")
        };
        assert!(signed(&key, &time));
        assert!(!signed("wrong", &time) && !signed(&key, "1800000"), "by another, and long ago");
    }

    #[tokio::test]
    async fn a_guest_gets_what_they_were_given() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, host) = start(folder.path()).await;
        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW | Caps::DISPLAY, ..Default::default() }, 0, true).unwrap();
        let guest = AgentClient::new(&host, &share.token().unwrap());
        assert!(guest.sync(&SyncRequest::default()).await.unwrap_err().to_string().contains("consent"));
        assert_eq!(engine.access.waiting()[0].label, "Anna");

        let owner = AgentClient::new(&host, &engine.config().master_key);
        assert_eq!(owner.guests().await.unwrap().guests[0].session, "pending");
        owner.answer_guest(&share.id, true).await.unwrap();
        guest.sync(&SyncRequest::default()).await.unwrap();
        assert!(guest.can(Capability::Display) && !guest.can(Capability::DisplayMain));
        assert!(guest.scripts().await.unwrap().is_empty());
        for refused in [guest.drives().await.err(), guest.guests().await.err()] {
            assert!(matches!(refused, Some(ApiError::Refused { status: 403, .. })), "{refused:?}");
        }
        engine.update_share("", &share.id, "", Policy { caps: Caps::DISKS, ..Default::default() }, true, 0).unwrap();
        assert!(guest.drives().await.is_ok() && guest.scripts().await.is_err());
        owner.revoke_guest(&share.id).await.unwrap();
        assert!(guest.drives().await.is_err() && engine.access.sessions().is_empty());
    }

    #[tokio::test]
    async fn a_guest_plugs_in_only_what_they_may() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, host) = start(folder.path()).await;
        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW | Caps::GAMEPAD, ..Default::default() }, 0, false).unwrap();
        let (owner, guest) = (AgentClient::new(&host, &engine.config().master_key), AgentClient::new(&host, &share.token().unwrap()));
        guest.sync(&SyncRequest::default()).await.unwrap();
        let device = |name: &str| device::Batch::read(json!([{ "device": name }]).to_string().as_bytes()).unwrap().devices;
        let put = async |client: &AgentClient, name: &str| client.replace_devices(&serde_json::from_value::<Vec<_>>(json!(device(name))).unwrap()).await;
        put(&owner, "drive").await.unwrap();
        assert!(put(&guest, "drive").await.is_err());
        put(&guest, "gamepad").await.unwrap();
        let names = || crate::engine::lock(&engine.devices).iter().map(|d| d.device.clone()).collect::<Vec<_>>();
        assert_eq!(names(), ["drive", "gamepad"], "the owner's stays");
        assert_eq!(guest.device_info().await.unwrap().devices.len(), 2);
        assert!(guest.stop_all_devices().await.is_err());
        put(&owner, "mouse").await.unwrap();
        assert_eq!(names(), ["mouse"]);
    }

    /// Signed as clients do it, without a body.
    pub fn headers(key: &str, token: &str, method: &str, path: &str) -> HeaderMap {
        let time = Utc::now().timestamp().to_string();
        let mut headers = HeaderMap::new();
        headers.insert("x-auth-signature", crypto::sign_request(key.as_bytes(), method, path, &time, b"").parse().unwrap());
        headers.insert("x-auth-timestamp", time.parse().unwrap());
        if !token.is_empty() {
            headers.insert("x-access-token-id", token.parse().unwrap());
        }
        headers
    }

    pub async fn open(host: &str, path: &str, key: &str, token: &str) -> Socket {
        let mut request = format!("ws://{host}{path}").into_client_request().unwrap();
        request.headers_mut().extend(headers(key, token, "GET", path));
        connect_async(request).await.unwrap().0
    }

    async fn mouse(host: &str, key: &str, token: &str) -> Socket {
        open(host, "/api/mouse/ws", key, token).await
    }

    pub type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    pub async fn press(socket: &mut Socket) -> bool {
        let _ = socket.send(Message::text(r#"{"action":"touch","x":5,"y":6,"button_state":1}"#)).await;
        loop {
            match socket.next().await {
                Some(Ok(Message::Text(answer))) => return answer.contains("true"),
                Some(Ok(Message::Ping(_))) => {}
                _ => return false,
            }
        }
    }

    #[tokio::test]
    async fn no_button_stays_down() {
        let folder = tempfile::tempdir().unwrap();
        let notes = Notes::default();
        let engine = engine_with(folder.path(), Desk { input: Input::new(Box::new(notes.clone())), ..Desk::none() });
        tokio::spawn(serve::api(engine.clone()));
        let host = engine.bound().wait_for(Option::is_some).await.unwrap().unwrap().to_string();
        let released = async || {
            for _ in 0..100 {
                if notes.0.lock().unwrap().last().is_some_and(|n| n == "-Left") {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            false
        };
        let mut owner = mouse(&host, &engine.config().master_key, "").await;
        assert!(press(&mut owner).await);
        assert_eq!(notes.take(), ["to 5 6", "+Left"]);
        drop(owner);
        assert!(released().await, "the client is gone");

        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW | Caps::INPUT, ..Default::default() }, 0, false).unwrap();
        let mut guest = mouse(&host, &share.local_secret, &share.id).await;
        assert!(press(&mut guest).await);
        engine.update_share("", &share.id, "", Policy { caps: Caps::VIEW, ..Default::default() }, false, 0).unwrap();
        assert!(!press(&mut guest).await && released().await, "the guest may not any more");
    }

    #[tokio::test]
    async fn strict_mode_keeps_even_the_key_out() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, host) = start(folder.path()).await;
        engine.set_security("", false, true).unwrap();
        let owner = AgentClient::new(&host, &engine.config().master_key);
        assert!(owner.scripts().await.is_err() && owner.sync(&SyncRequest::default()).await.is_err());
    }

    #[tokio::test]
    async fn the_link_stays_on_this_computer() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, host) = start(folder.path()).await;
        let link = usbridge_agent_admin::pairing_link(host.rsplit_once(':').unwrap().1.parse().unwrap()).await.unwrap();
        assert!(link.is_empty() || link.contains(&engine.config().master_key));

        let of = |peer: [u8; 4], pairs: &[(&'static str, &'static str)]| {
            let headers = pairs.iter().map(|(k, v)| (k.parse().unwrap(), HeaderValue::from_static(v))).collect();
            is_this_computer(Some(&Peer(peer.into())), &headers)
        };
        let here = [127, 0, 0, 1];
        assert!(of(here, &[("host", "localhost:8080")]) && of(here, &[("host", "127.0.0.1")]));
        assert!(!of([10, 0, 0, 2], &[("host", "127.0.0.1")]));
        assert!(!of(here, &[("host", "127.0.0.1"), ("origin", "http://127.0.0.1")]), "a page");
        assert!(!of(here, &[("host", "evil.example:8080")]), "a page whose name points here");
    }

    #[tokio::test]
    async fn listens_on_the_new_address() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, old) = start(folder.path()).await;
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        engine.listen_on("127.0.0.1", free.port()).unwrap();
        engine.bound().wait_for(|b| *b == Some(free)).await.unwrap();
        AgentClient::new(&free.to_string(), "").ping().await.unwrap();
        assert!(AgentClient::new(&old, "").ping().await.is_err());
        assert!(engine.listen_on("", 0).is_err());
    }

    #[test]
    fn time_reads_like_gos() {
        assert_eq!(duration(Duration::from_secs(3723)), "1h2m3s");
        assert_eq!(duration(Duration::from_secs(60)), "1m0s");
    }
}
