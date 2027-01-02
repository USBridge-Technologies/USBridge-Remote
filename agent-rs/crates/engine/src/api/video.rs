//! What clients see: which monitor, and how the picture is sent.

use std::sync::Arc;

use axum::{Extension, body::Bytes, extract::{Path, Query, State}, http::StatusCode, response::Response};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use usbridge_agent_admin::types::Caps;
use usbridge_agent_host::screens::{ScreenError, made::Shape};

use super::{Api, guard::Caller, reply::{fail, ok, parse}};
use crate::{display::{Mode, captured}, engine::{EngineError, lock}, streamer::{outputs::VIRTUAL, picture::H264}, virtual_monitor};

/// What clients show for a codec.
fn codec(id: &str) -> Value {
    let (name, about) = match id {
        "h265" => ("H.265", "H.265 (HEVC) Hardware Encoding"),
        "av1" => ("AV1", "AV1 Hardware Encoding"),
        "pyrowave" => ("PyroWave", "PyroWave intra-only wavelet codec for a fast local link"),
        _ => ("H.264", "H.264 (AVC) Hardware Encoding"),
    };
    json!({ "id": id, "name": name, "description": about, "transport": "rtp", "encoding": id })
}

/// Whether the picture gets the shape of the source or of the desktop.
fn shape(path: &str) -> &'static str {
    match () {
        () if cfg!(windows) => "source",
        () if cfg!(target_os = "linux") && (path.starts_with("drm:") || (path.starts_with("raw:") && path.contains('|'))) => "desktop",
        () => "",
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct About {
    device: String,
}

pub(super) async fn info(State(api): State<Arc<Api>>, Query(About { device }): Query<About>) -> Response {
    let (streamer, config) = (&api.engine.streamer, api.engine.config());
    let (devices, sends) = tokio::join!(api.engine.monitors(), streamer.sends());
    // Without a question about a certain one it is about what is streamed.
    let pin = streamer.pin();
    let asked = if device.trim().is_empty() { pin.as_str() } else { device.trim() };
    let made = asked.strip_prefix(VIRTUAL).and_then(|shape| shape.parse().ok()).map(virtual_monitor::device);
    let selected = made.as_ref().or_else(|| devices.iter().find(|d| d.path == asked)).or_else(|| captured(&devices, &pin)).or(devices.first());
    let modes = selected.map(|d| d.supported_modes.clone()).unwrap_or_default();
    let Mode { width, height, fps, .. } = modes.first().cloned().unwrap_or_else(|| Mode::new((1920, 1080), &[60]));
    let path = selected.map_or("desktop", |d| &d.path);
    let colors = sends.colors;
    let encoding = if colors.active_video_codec.is_empty() { H264 } else { &colors.active_video_codec };
    let mut info = json!({
        "device": path,
        "width": width,
        "height": height,
        "fps": fps.last(),
        "mode": "moonlight",
        "transport": "moonlight",
        "encoding": encoding,
        "streaming": false,
        "capture_modes": modes,
        "supported_modes": sends.codecs.iter().map(|id| codec(id)).collect::<Vec<_>>(),
        "available_devices": devices,
        "moonlight_host": streamer.setting("external_ip"),
        "sunshine_port": config.sunshine_port,
        "color_444_active": colors.active_chroma_444,
        "color_444_available": colors.color_444_available,
        "hdr_active": colors.active_hdr,
        "hdr_available": colors.hdr_available,
        "pyrowave_color_444_available": colors.pyrowave_color_444_available,
        "pyrowave_hdr_available": colors.pyrowave_hdr_available,
        "virtual_display_supported": api.engine.can_make_monitors().await,
        "streamer": streamer.name(),
    });
    if let Some(fec) = streamer.fec() {
        info["fec"] = json!(fec);
    }
    if let Some(mut source) = streamer.source() {
        if source.mode == "auto" && !modes.is_empty() {
            (source.width, source.height) = (width, height);
        }
        source.picture_shape = shape(path).into();
        info["source"] = json!(source);
    }
    ok("video_info", info)
}

pub(super) async fn devices(State(api): State<Arc<Api>>) -> Response {
    let mut devices = api.engine.monitors().await;
    devices.extend(api.engine.virtual_monitor().await);
    ok("video devices list", json!({ "count": devices.len(), "devices": devices }))
}

fn failed(code: &str, error: &EngineError) -> Response {
    let (status, code) = match error {
        EngineError::Screens(ScreenError::NotFound) => (StatusCode::NOT_FOUND, "monitor_not_found"),
        EngineError::Screens(ScreenError::LastOne) => (StatusCode::CONFLICT, "monitor_last_display"),
        EngineError::Screens(ScreenError::Unsupported) => (StatusCode::NOT_IMPLEMENTED, match code {
            "monitor_primary_failed" => "monitor_primary_unsupported",
            "monitor_power_failed" => "monitor_power_unsupported",
            other => other,
        }),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, code),
    };
    fail(status, code, &error.to_string())
}

pub(super) async fn set_device(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    let About { device } = parse(&body)?;
    api.engine.stream_device(&device).await.map_err(|e| failed("video_set_device_failed", &e))?;
    Ok(ok("video_device_set", ()))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Which {
    monitor_id: String,
    enabled: bool,
}

fn which(body: &[u8]) -> Result<Which, Response> {
    let which: Which = parse(body)?;
    if which.monitor_id.is_empty() { Err(fail(StatusCode::BAD_REQUEST, "invalid_json", "which monitor?")) } else { Ok(which) }
}

pub(super) async fn set_enabled(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    let Which { monitor_id, enabled } = which(&body)?;
    api.engine.switch_monitor(&monitor_id, enabled).await.map_err(|e| failed("monitor_power_failed", &e))?;
    Ok(ok("monitor_enabled", json!({ "monitor_id": monitor_id, "enabled": enabled })))
}

pub(super) async fn set_primary(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    let Which { monitor_id, .. } = which(&body)?;
    // Or the virtual one would take it back.
    let steps_back = async || {
        api.engine.set_virtual_alone(false)?;
        if api.engine.virtual_is_primary() { api.engine.set_virtual_primary(false).await.map(drop) } else { Ok(()) }
    };
    if api.engine.can_make_monitors().await
        && let Err(error) = steps_back().await
    {
        tracing::warn!(target: "display", %error, "the virtual monitor may become the main one again");
    }
    api.engine.make_primary(&monitor_id).await.map_err(|e| failed("monitor_primary_failed", &e))?;
    Ok(ok("monitor_primary", json!({ "monitor_id": monitor_id })))
}

#[derive(Deserialize)]
struct Made {
    width: u32,
    height: u32,
    fps: u32,
    primary: Option<bool>,
    #[serde(default)]
    exclusive: bool,
}

/// It comes when a client looks at it.
pub(super) async fn make(State(api): State<Arc<Api>>, Extension(caller): Extension<Caller>, body: Bytes) -> Result<Response, Response> {
    let refuse = |code| fail(StatusCode::BAD_REQUEST, code, "");
    if !api.engine.can_make_monitors().await {
        return Err(refuse("virtual_displays_unsupported"));
    }
    let Made { width, height, fps, primary, exclusive } = parse(&body)?;
    let shape: Shape = Shape { width, height, hz: fps }.to_string().parse().map_err(|_| refuse("invalid_resolution"))?;
    let may = |caps| caller.0.as_ref().is_none_or(|guest| guest.policy.caps.contains(caps));
    if virtual_monitor::has_to_be_primary(api.engine.streamer.kind()) && !may(Caps::DISPLAY_MAIN) {
        return Err(fail(StatusCode::FORBIDDEN, "access_denied", "here the virtual monitor is always the main one"));
    }
    let primary = primary.unwrap_or(true) && may(Caps::DISPLAY_MAIN);
    let set = async || {
        api.engine.set_virtual_primary(primary).await?;
        api.engine.set_virtual_alone(exclusive && may(Caps::DISPLAY_EXCLUSIVE))
    };
    set().await.map_err(|e| failed("virtual_display_failed", &e))?;
    *lock(&api.engine.display.offered) = Some(shape);
    Ok(ok("virtual_display_created", virtual_monitor::device(shape)))
}

pub(super) async fn remove(State(api): State<Arc<Api>>, Path(id): Path<String>) -> Result<Response, Response> {
    api.engine.remove_virtual(&id).await.map_err(|e| failed("virtual_display_unpin_failed", &e))?;
    Ok(ok("virtual_display_deleted", ()))
}

pub(super) async fn make_primary(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        primary: bool,
    }
    if !api.engine.can_make_monitors().await {
        return Err(fail(StatusCode::BAD_REQUEST, "virtual_displays_unsupported", ""));
    }
    let Wanted { primary } = parse(&body)?;
    let live = api.engine.set_virtual_primary(primary).await.map_err(|e| failed("virtual_display_primary_failed", &e))?;
    Ok(ok("virtual_display_primary", json!({ "primary": primary, "applied_live": live })))
}

pub(super) async fn session_starts(State(api): State<Arc<Api>>) -> Response {
    api.engine.session_starts().await;
    ok("session_start", ())
}

pub(super) async fn session_ends(State(api): State<Arc<Api>>) -> Response {
    api.engine.session_ends().await;
    ok("session_end", ())
}

/// It notices a new setting only when it starts.
async fn settle(api: &Api, changed: Result<bool, crate::streamer::StreamerError>, set: &str, not_set: &str) -> Result<Response, Response> {
    let refuse = |why: String| fail(StatusCode::BAD_REQUEST, not_set, &why);
    let changed = changed.map_err(|e| refuse(e.to_string()))?;
    if changed && api.engine.streamer.running() {
        api.engine.restart_streamer().await.map_err(|e| refuse(e.to_string()))?;
    }
    Ok(ok(set, json!({ "changed": changed })))
}

pub(super) async fn set_fec(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Deserialize)]
    struct Wanted {
        percent: u32,
        #[serde(default)]
        auto: bool,
    }
    let Wanted { percent, auto } = parse(&body)?;
    settle(&api, api.engine.streamer.set_fec(percent, auto), "video_fec_set", "video_fec_failed").await
}

pub(super) async fn set_source(State(api): State<Arc<Api>>, body: Bytes) -> Result<Response, Response> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Wanted {
        mode: String,
        width: u32,
        height: u32,
    }
    let Wanted { mode, width, height } = parse(&body)?;
    settle(&api, api.engine.streamer.set_source(&mode, width, height), "video_source_set", "video_source_failed").await
}

/// What is on the streamed monitor now, as a picture.
pub(super) async fn screen(State(api): State<Arc<Api>>) -> Response {
    api.engine.find_streamed().await;
    let of = api.engine.display.streamed();
    match api.engine.display.ask(move |screens| screens.picture(of)).await {
        Ok(picture) => ok("screen", json!({ "format": "png-base64", "width": picture.width, "height": picture.height, "image_base64": BASE64_STANDARD.encode(&picture.png), "timestamp": Utc::now() })),
        Err(error) => fail(StatusCode::INTERNAL_SERVER_ERROR, "screen_failed", &error.to_string()),
    }
}

/// Very old clients ask for the plugged in devices this way.
pub(super) async fn plugged_in(State(api): State<Arc<Api>>) -> Response {
    let devices: Vec<Value> = lock(&api.engine.devices).iter().map(|d| json!({ "name": d.device, "path": d.server, "connected": true, "description": d.kind })).collect();
    ok("devices", devices)
}

#[cfg(test)]
mod tests {
    use usbridge_agent_admin::types::{Caps, Policy};
    use usbridge_agent_host::{screens::{Monitor, Stage}, sound::Silence};
    use usbridge_core::api::{AgentClient, types::{SyncRequest, VirtualDisplay}};

    use super::*;
    use crate::{Engine, engine::{Desk, tests::engine_with}, serve, streamer::kind::Kind};

    async fn start(folder: &std::path::Path, desk: Desk) -> (Arc<Engine>, AgentClient, String) {
        let engine = engine_with(folder, desk);
        // Its real settings are beside this program.
        *lock(&engine.streamer.kind) = Kind::Rubylight;
        tokio::spawn(serve::api(engine.clone()));
        let host = engine.bound().wait_for(Option::is_some).await.unwrap().unwrap().to_string();
        let owner = AgentClient::new(&host, &engine.config().master_key);
        (engine, owner, host)
    }

    /// Only Windows lets the system name the monitors in every streamer.
    #[cfg(windows)]
    #[tokio::test]
    async fn monitors_are_picked_and_switched() {
        let folder = tempfile::tempdir().unwrap();
        use usbridge_agent_host::input::{FAR, Input, Notes};
        let (stage, notes) = (Stage::with(&["DELL", "LG"]), Notes::default());
        let (engine, owner, host) = start(folder.path(), Desk { screens: Box::new(stage.clone()), input: Input::new(Box::new(notes.clone())), ..Desk::none() }).await;
        let monitors = owner.monitors().await.unwrap();
        assert_eq!((monitors.len(), monitors[1].name.as_str(), monitors[0].monitor_primary), (2, "LG (1920x1080)", Some(true)));
        let info = owner.video_info().await.unwrap();
        assert_eq!((info.device.as_str(), info.width, info.fps, info.encoding.as_str(), info.supported_modes.len()), (r"winid:\\.\DISPLAY1", 1920, 240, "h264", 1));

        let far = async || {
            engine.let_go(None, std::time::Duration::ZERO).await;
            notes.take();
            let mut mouse = super::super::tests::open(&host, "/api/mouse/ws", &engine.config().master_key, "").await;
            super::super::tests::press(&mut mouse).await;
            notes.take().remove(0)
        };
        assert_eq!(far().await, "at 0 0");
        owner.select_monitor(&monitors[1].path).await.unwrap();
        assert_eq!((engine.streamer.pin().as_str(), engine.config().sunshine_output_name.as_str()), (r"\\.\DISPLAY2", r"\\.\DISPLAY2"));
        assert_eq!(owner.video_info().await.unwrap().device, monitors[1].path, "clients mark the one they see");
        assert_eq!(engine.display.streamed().unwrap().at(FAR, 0), (3839, 0));
        assert_eq!(far().await, "at 1920 0", "the pointer goes where the client looks");

        owner.set_monitor_enabled("id-LG", false).await.unwrap();
        assert_eq!(owner.monitors().await.unwrap()[1].name, "LG (off)");
        assert!(owner.set_monitor_enabled("id-DELL", false).await.is_err());
        assert!(owner.set_monitor_primary("id-none").await.is_err());
        // Picking one that is off switches it on.
        owner.select_monitor("monitor:id-LG").await.unwrap();
        assert!(stage.0.lock().unwrap()[1].on);
        owner.set_monitor_primary("id-LG").await.unwrap();
        assert!(stage.0.lock().unwrap()[1].primary);

        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW, ..Default::default() }, 0, false).unwrap();
        let guest = AgentClient::new(&host, &share.token().unwrap());
        guest.sync(&SyncRequest::default()).await.unwrap();
        assert_eq!(guest.monitors().await.unwrap().len(), 2);
        assert!(guest.select_monitor(&monitors[0].path).await.is_err() && guest.set_monitor_enabled("id-LG", false).await.is_err());

        // The chosen one is gone, and only one is left.
        stage.0.lock().unwrap().pop();
        engine.forget_what_is_gone().await.unwrap();
        assert_eq!(engine.streamer.pin(), r"\\.\DISPLAY1");
    }

    #[tokio::test]
    async fn a_client_makes_its_own_monitor() {
        let folder = tempfile::tempdir().unwrap();
        let stage = Stage::with(&["DELL"]);
        let (engine, owner, host) = start(folder.path(), Desk { screens: Box::new(stage.clone()), ..Desk::none() }).await;
        let wanted = |primary, exclusive| VirtualDisplay { width: 2560, height: 1440, fps: 120, primary, exclusive };
        assert!(!owner.video_info().await.unwrap().virtual_display_supported);
        assert!(owner.add_virtual_display(&wanted(true, true)).await.is_err());

        let ours = Monitor { id: "id-VDD".into(), name: "VDD".into(), ours: true, ..Default::default() };
        stage.0.lock().unwrap().push(ours);
        owner.add_virtual_display(&wanted(true, true)).await.unwrap();
        assert!(owner.add_virtual_display(&VirtualDisplay { width: 0, ..wanted(true, true) }).await.is_err());
        let path = "virtual:2560x1440@120";
        let made = async || owner.monitors().await.unwrap().into_iter().find(|m| m.path == path);
        assert_eq!(made().await.unwrap().enabled, Some(false));
        owner.select_monitor(path).await.unwrap();
        assert_eq!(owner.video_info().await.unwrap().device, path);
        owner.begin_video_session().await.unwrap();
        assert_eq!(made().await.map(|m| (m.enabled, m.primary)), Some((Some(true), Some(true))));
        assert!(!stage.0.lock().unwrap()[0].on);
        owner.end_video_session().await.unwrap();
        assert!(stage.0.lock().unwrap()[0].on);

        // A guest without these rights changes nothing for whoever sits there.
        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW | Caps::DISPLAY, ..Default::default() }, 0, false).unwrap();
        let guest = AgentClient::new(&host, &share.token().unwrap());
        guest.sync(&SyncRequest::default()).await.unwrap();
        guest.add_virtual_display(&wanted(true, true)).await.unwrap();
        assert!(!engine.virtual_is_primary() && !engine.config().virtual_display_exclusive);
        assert!(guest.set_virtual_display_primary(path, true).await.is_err());

        owner.remove_virtual_display(path).await.unwrap();
        assert!(made().await.is_none() && !engine.streamer.pin().starts_with("virtual:"));
    }

    #[tokio::test]
    async fn a_client_picks_what_it_hears() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, owner, _) = start(folder.path(), Desk { sound: Box::new(Silence::with(&["Speakers", "Headphones"])), ..Desk::none() }).await;
        let outputs = owner.audio_devices().await.unwrap();
        assert_eq!((outputs.len(), outputs[1].path.as_str()), (2, "id-Headphones"));
        assert_eq!(owner.audio_info().await.unwrap().device_name, "Speakers");
        owner.select_audio("id-Headphones").await.unwrap();
        let info = owner.audio_info().await.unwrap();
        assert_eq!((info.device_name.as_str(), info.streaming), ("Headphones", true));
        engine.forget_missing_sound().await.unwrap();
        assert_eq!(engine.streamer.setting("audio_sink"), "id-Headphones");
    }

    #[test]
    fn only_some_captures_have_the_shape_of_the_desktop() {
        assert_eq!(shape("drm:0"), if cfg!(windows) { "source" } else if cfg!(target_os = "linux") { "desktop" } else { "" });
    }
}
