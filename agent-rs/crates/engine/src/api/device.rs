//! The machine itself: what is plugged into it, how it is and how busy.

use std::{io, sync::Arc};

use axum::{Extension, body::Bytes, extract::State, http::StatusCode, response::Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use usbridge_agent_host::{load::Watch, stats::{self, Stats, Traffic}};

use super::{Api, guard::{Caller, right_for}, reply::{fail, ok}, system};
use crate::{Engine, engine::lock, streamer::kind::Kind};

/// What the client has plugged in. This agent only keeps the list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub device: String,
    #[serde(rename = "type", skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub port: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub vendor_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub product_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub product_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub manufacturer: String,
    #[serde(skip_deserializing)]
    created_at: String,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Device {
    fn settle(mut self) -> Self {
        self.kind = match self.device.as_str() {
            "drive" if self.port > 0 => "nbd".into(),
            "drive" => "local".into(),
            "keyboard" | "mtp" => self.device.clone(),
            _ if self.kind.trim().is_empty() => self.device.clone(),
            _ => self.kind,
        };
        self.created_at = Utc::now().to_rfc3339();
        self
    }

    fn name(&self) -> &str {
        [&self.product_name, &self.server, &self.device].into_iter().map(|n| n.trim()).find(|n| !n.is_empty()).unwrap_or_default()
    }
}

/// A list, or a list with a name. `merge` adds to what is there.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Batch {
    pub devices: Vec<Device>,
    merge: bool,
}

impl Batch {
    pub fn read(body: &[u8]) -> serde_json::Result<Self> {
        if body.trim_ascii().is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_slice::<Vec<Device>>(body).map(|devices| Self { devices, merge: false }).or_else(|_| serde_json::from_slice(body))
    }
}

pub(super) async fn start(State(api): State<Arc<Api>>, Extension(caller): Extension<Caller>, body: Bytes) -> Result<Response, Response> {
    let batch = Batch::read(&body).map_err(|e| fail(StatusCode::BAD_REQUEST, "invalid_request", &e.to_string()))?;
    // A network adapter is something only a KVM can be.
    let new = batch.devices.into_iter().filter(|d| d.device != "rndis").map(Device::settle);
    let mut devices = lock(&api.engine.devices);
    // Guests change only the kinds they may use.
    devices.retain(|old| batch.merge || caller.0.as_ref().is_some_and(|guest| !guest.policy.caps.contains(right_for(&old.device))));
    devices.extend(new);
    Ok(ok("devices_started", json!({ "count": devices.len() })))
}

pub(super) async fn stop(State(api): State<Arc<Api>>) -> Response {
    lock(&api.engine.devices).clear();
    ok("devices_stopped", ())
}

pub(super) async fn info(State(api): State<Arc<Api>>) -> Response {
    ok("device_info", about(&api))
}

pub(super) fn about(api: &Api) -> Value {
    let devices: Vec<Value> = lock(&api.engine.devices).iter().enumerate().map(|(n, device)| {
        let mut shown = json!(device);
        shown["id"] = (n + 1).into();
        shown["status"] = "connected".into();
        shown["name"] = device.name().into();
        shown
    }).collect();
    json!({ "count": devices.len(), "devices": devices, "agent_os": about_system(), "agent_display": display(), "agent_protocol": api.engine.protocol() })
}

pub(super) async fn status(State(api): State<Arc<Api>>) -> Response {
    let names: Vec<String> = lock(&api.engine.devices).iter().map(|d| d.device.clone()).collect();
    ok("device_status", json!({ "available": true, "unmount_available": !names.is_empty(), "version": "software", "connected_devices": names, "keyboard_available": true, "rndis_available": false }))
}

/// There is nothing to start or stop: who asks wants the devices gone.
pub(super) async fn service_stop(State(api): State<Arc<Api>>) -> Response {
    lock(&api.engine.devices).clear();
    ok("service_stopped", ())
}

pub(super) async fn service_restart(State(api): State<Arc<Api>>) -> Response {
    lock(&api.engine.devices).clear();
    ok("service_restarted", ())
}

/// What draws the desktop, where there are several.
fn display() -> &'static str {
    let has = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    match () {
        () if !cfg!(target_os = "linux") => "",
        () if has("WAYLAND_DISPLAY") => "Wayland",
        () if has("DISPLAY") => "X11",
        () => "Unknown",
    }
}

fn about_system() -> String {
    match std::env::consts::OS {
        "windows" => "Windows".into(),
        "macos" => "macOS".into(),
        "linux" => format!("Linux ({})", display()),
        other => other.into(),
    }
}

impl Engine {
    /// What the streamer lets clients do; clients show it as a plan.
    pub(super) fn protocol(&self) -> String {
        match self.account.license() {
            _ if self.streamer.kind() != Kind::Usbridge => "opensource".into(),
            Some(license) if license.is_paid() => license.tier,
            _ => "free".into(),
        }
    }
}

/// How busy this computer is, watched only while somebody asks.
#[derive(Default)]
pub struct Meters {
    load: Watch,
    traffic: Traffic,
}

pub(super) async fn metrics(State(api): State<Arc<Api>>) -> Response {
    let engine = api.engine.clone();
    let read = tokio::task::spawn_blocking(move || {
        let mut meters = lock(&engine.meters);
        (stats::read(), meters.traffic.bits(), meters.load.latest())
    });
    match read.await.map_err(io::Error::other) {
        Ok((Stats { uptime, memory_used, memory, disk_used, disk }, traffic, load)) => ok("host_metrics", json!({
            "version": env!("CARGO_PKG_VERSION"),
            "os": system(),
            "uptime_sec": uptime.as_secs(),
            "cpu_percent": load.as_ref().map(|l| l.cpu),
            "gpu_percent": load.as_ref().and_then(|l| l.drawing()),
            "gpu_encode_percent": load.as_ref().and_then(|l| l.encoding()),
            "mem_used": memory_used,
            "mem_total": memory,
            "disk_used": disk_used,
            "disk_total": disk,
            "net_bits_per_sec": traffic,
        })),
        Err(error) => fail(StatusCode::INTERNAL_SERVER_ERROR, "host_metrics_failed", &error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_come_in_two_ways() {
        let named = Batch::read(br#"{"merge":true,"devices":[{"device":"drive","port":10809,"server":"10.0.0.2","read_only":true}]}"#).unwrap();
        assert!(named.merge);
        let drive = named.devices.into_iter().next().unwrap().settle();
        assert_eq!((drive.kind.as_str(), drive.name()), ("nbd", "10.0.0.2"));
        let bare = Batch::read(br#"[{"device":"mouse","type":"touch"},{"device":"gamepad"}]"#).unwrap();
        let kinds: Vec<_> = bare.devices.into_iter().map(|d| d.settle().kind).collect();
        assert!(!bare.merge && kinds == ["touch", "gamepad"]);
        assert!(Batch::read(b" ").unwrap().devices.is_empty());
        assert!(Batch::read(b"7").is_err());
    }
}
