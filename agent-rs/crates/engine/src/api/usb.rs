//! USB devices of clients. Their data does not come this way: the client and
//! the broker talk to each other.

use std::sync::Arc;

use axum::{body::Bytes, extract::State, http::{Method, StatusCode}, response::Response};
use serde::Deserialize;
use serde_json::{Value, json};
use usbridge_usbip::wacom::Tablet;

use super::{Api, reply::{fail, ok, parse}, system};
use crate::usb::{TextMode, browser::{Kind, Ticket}};

async fn shown(api: &Api) -> Value {
    let mut shown = json!(api.engine.usb_state().await);
    shown["platform"] = system().into();
    shown
}

pub(super) async fn status(State(api): State<Arc<Api>>) -> Response {
    ok("usb_passthrough", shown(&api).await)
}

pub(super) async fn install(State(api): State<Arc<Api>>) -> Result<Response, Response> {
    let engine = api.engine.clone();
    // The setup goes on if the client does not wait for it.
    let done = tokio::spawn(async move { engine.install_usb_driver().await }).await.map_err(std::io::Error::other).flatten();
    done.map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, "driver_install_failed", &e.to_string()))?;
    Ok(ok("drivers_installed", shown(&api).await))
}

pub(super) async fn session(State(api): State<Arc<Api>>, body: Bytes) -> Response {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Wanted {
        action: String,
    }
    let Wanted { action } = serde_json::from_slice(&body).unwrap_or_default();
    let broker = shown(&api).await;
    ok("usb_passthrough_session", json!({ "action": action, "listen_port": broker["listen_port"], "broker": broker }))
}

async fn for_browser(api: &Api, kind: Kind) -> Response {
    let engine = &api.engine;
    let config = engine.config();
    match engine.usb.browser.make(kind, &config.master_key).await {
        // By these the client tells the broker where the device is.
        Ok(Ticket { id, address, number }) => ok("browser_usb_session", json!({
            "bus_id": id,
            "export_host": address.ip(),
            "export_service": address.port().to_string(),
            "tunnel_nonce": hex::encode(number),
            "broker_addr": format!("127.0.0.1:{}", engine.usb.port(&config)),
        })),
        Err(error) => fail(StatusCode::INTERNAL_SERVER_ERROR, "browser_session_failed", &error.to_string()),
    }
}

pub(super) async fn browser_gamepad(State(api): State<Arc<Api>>) -> Response {
    for_browser(&api, Kind::Gamepad).await
}

pub(super) async fn browser_tablet(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        vendor_id: u16,
        product_id: u16,
        #[serde(default)]
        product_name: String,
    }
    let wanted: Wanted = parse(&body)?;
    let tablet = Tablet::new(wanted.vendor_id, wanted.product_id, &wanted.product_name)
        .ok_or_else(|| fail(StatusCode::BAD_REQUEST, "browser_pen_session_failed", "this tablet is not known"))?;
    Ok(for_browser(&api, Kind::Tablet(tablet)).await)
}

pub(super) async fn text_mode(State(api): State<Arc<Api>>, method: Method, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        mode: String,
    }
    let usb = &api.engine.usb;
    if method == Method::POST {
        let refuse = |why: &str| fail(StatusCode::SERVICE_UNAVAILABLE, "text_mode_failed", why);
        let mode = TextMode::parse(&parse::<Wanted>(&body)?.mode).ok_or_else(|| refuse("there is no such mode"))?;
        usb.set_text_mode(mode).await.map_err(|e| refuse(&e.to_string()))?;
    }
    Ok(ok("text_mode", json!({ "mode": usb.text_mode().name() })))
}
