//! What the agent sends and takes. Missing fields read as defaults, since
//! agents of every age answer these.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

macro_rules! model {
    ($($(#[$meta:meta])* $name:ident { $($(#[$field_meta:meta])* $field:ident: $ty:ty,)* })*) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
            #[serde(default)]
            pub struct $name { $($(#[$field_meta])* pub $field: $ty,)* }
        )*
    };
}

/// Go sends `null` for an empty slice or map.
fn list<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

model! {
    /// Encrypted payload of `/api/auth/sync`.
    SyncRequest {
        #[serde(skip_serializing_if = "String::is_empty")] moonlight_pin: String,
        /// Whom the PIN is for: the hash of this client's certificate.
        #[serde(skip_serializing_if = "String::is_empty")] moonlight_client: String,
        /// What this device is called.
        #[serde(skip_serializing_if = "String::is_empty")] device: String,
        #[serde(skip_serializing_if = "String::is_empty")] tailscale_key: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")] tailscale_register: bool,
        #[serde(skip_serializing_if = "String::is_empty")] hostname: String,
        #[serde(skip_serializing_if = "String::is_empty")] client_id: String,
    }
    SyncResponse {
        tailscale_status: Option<TailscaleStatus>,
        sunshine_status: String,
        raw_hid_supported: bool,
        access_caps: u32,
    }
    TailscaleStatus { running: bool, logged_in: bool, backend: String, dns_name: String, host_name: String, ip4: String, auth_url: String, }

    /// Live load of the host; `None` where the platform cannot tell.
    HostMetrics {
        version: String,
        os: String,
        uptime_sec: u64,
        cpu_percent: Option<f32>,
        mem_used: u64,
        mem_total: u64,
        disk_used: u64,
        disk_total: u64,
        gpu_percent: Option<f32>,
        gpu_encode_percent: Option<f32>,
        net_bits_per_sec: Option<u64>,
    }

    DeviceInfo {
        #[serde(deserialize_with = "list")] devices: Vec<Device>,
        mount_in_progress: bool,
        last_mount_error: String,
        agent_os: String,
        agent_display: String,
        agent_protocol: String,
        usb_broker: bool,
        /// The KVM's network card can also be its USB setup network.
        setup_network: bool,
        usb_endpoints: Option<UsbEndpoints>,
    }
    Device {
        id: i64,
        device: String,
        status: String,
        vendor_id: String,
        product_id: String,
        product_name: String,
        manufacturer: String,
        server: String,
        port: u16,
        #[serde(rename = "type")] kind: String,
        name: String,
        drive_mode: String,
    }
    EndpointCount { #[serde(rename = "in")] input: u32, #[serde(rename = "out")] output: u32, }
    EndpointUse { kind: String, name: String, #[serde(rename = "in")] input: u32, #[serde(rename = "out")] output: u32, }
    /// What a KVM's USB port can carry. `costs` is by kind of device.
    UsbEndpoints {
        budget: EndpointCount,
        used: EndpointCount,
        #[serde(deserialize_with = "list")] functions: Vec<EndpointUse>,
        #[serde(deserialize_with = "list")] costs: HashMap<String, EndpointCount>,
    }
    DeviceStart {
        device: String,
        #[serde(rename = "type", skip_serializing_if = "String::is_empty")] kind: String,
        #[serde(skip_serializing_if = "String::is_empty")] rndis_mode: String,
        #[serde(skip_serializing_if = "String::is_empty")] server: String,
        #[serde(skip_serializing_if = "Option::is_none")] port: Option<u16>,
        #[serde(skip_serializing_if = "String::is_empty")] export_name: String,
        #[serde(skip_serializing_if = "Option::is_none")] keyboard_mode: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")] display_count: Option<u32>,
        read_only: bool,
        #[serde(skip_serializing_if = "String::is_empty")] drive_mode: String,
        vendor_id: String,
        product_id: String,
        product_name: String,
        manufacturer: String,
    }

    VideoInfo {
        device: String,
        width: u32,
        height: u32,
        fps: u32,
        encoding: String,
        streaming: bool,
        streamer: String,
        #[serde(deserialize_with = "list")] supported_modes: Vec<VideoMode>,
        #[serde(deserialize_with = "list")] capture_modes: Vec<CaptureMode>,
        /// Of the test picture that the machine draws itself; empty: as captured.
        #[serde(deserialize_with = "list")] bench_modes: Vec<CaptureMode>,
        color_444_available: bool,
        hdr_available: bool,
        virtual_display_supported: bool,
        fec: Option<Fec>,
        source: Option<VideoSource>,
        sunshine_port: u16,
    }
    /// What of the screen is streamed. `picture_shape` is whose shape the
    /// picture has: of the `source`, of the `desktop`, or as asked if empty.
    VideoSource { mode: String, width: u32, height: u32, picture_shape: String, }
    VideoMode { id: String, name: String, description: String, }
    CaptureMode { width: u32, height: u32, #[serde(deserialize_with = "list")] fps: Vec<u32>, pixel_format: String, }
    Fec { percent: u8, auto: bool, auto_supported: bool, min_percent: u8, max_percent: u8, }
    /// A monitor, capture card or sound output.
    SystemDevice {
        name: String,
        path: String,
        bus: String,
        connected: bool,
        description: String,
        monitor_id: String,
        enabled: Option<bool>,
        monitor_primary: Option<bool>,
        primary: Option<bool>,
    }
    AudioInfo { streaming: bool, device_path: String, device_name: String, muted: bool, }
    VirtualDisplay { width: u32, height: u32, fps: u32, primary: bool, exclusive: bool, }

    Drive { name: String, size: u64, free_space: u64, size_human: String, is_mounted: bool, file_type: String, is_valid: bool, source_type: String, source_path: String, }
    DriveList { #[serde(deserialize_with = "list")] drives: Vec<Drive>, path: String, }
    Snapshot { name: String, date: String, timestamp: i64, size: u64, size_human: String, changelog: String, files_count: u64, is_latest: bool, connected: bool, }
    Leds { power: bool, hdd: bool, }

    // A KVM writes these names in capitals.
    Script { #[serde(alias = "Name")] name: String, #[serde(rename = "desc", alias = "Description")] description: String, #[serde(alias = "Path")] path: String, }
    ScriptLog { #[serde(deserialize_with = "list")] lines: Vec<String>, total: usize, }
    ScriptStatus { path: String, running: bool, started_at: String, error: String, }

    IpConfig {
        mode: String,
        #[serde(skip_serializing_if = "String::is_empty")] ip: String,
        #[serde(skip_serializing_if = "String::is_empty")] netmask: String,
        #[serde(skip_serializing_if = "String::is_empty")] gateway: String,
        #[serde(skip_serializing_if = "String::is_empty")] dns: String,
    }
    Ethernet { available: bool, interface: String, connected: bool, ip: String, mac: String, speed: String, config: IpConfig, }
    Wifi { available: bool, interface: String, enabled: bool, connected: bool, connecting: bool, ssid: String, signal: i32, ip: String, last_error: String, config: IpConfig, }
    NetworkStatus { ethernet: Ethernet, wifi: Wifi, }
    WifiNetwork { ssid: String, signal: i32, security: String, connected: bool, }
    KvmEvent { timestamp: String, #[serde(rename = "type")] kind: String, short_desc: String, detail_desc: String, }
    UpdateStatus { version: String, checking: bool, updating: bool, progress: i32, status: String, message: String, }
    SnapshotTiming { quiet_period_sec: u32, min_snapshot_gap_sec: u32, max_snapshot_interval_sec: u32, }
    SdCard {
        present: bool,
        mounted: bool,
        filesystem: String,
        total_bytes: u64,
        used_bytes: u64,
        free_bytes: u64,
        format_allowed: bool,
        format_blocked_by: String,
        formatting: bool,
        format_step: String,
        format_error: String,
        snapshots: SnapshotTiming,
    }
    PowerStep { value: i64, label: String, }
    PowerRow { key: String, label: String, #[serde(deserialize_with = "list")] steps: Vec<PowerStep>, value: i64, #[serde(rename = "default")] stock: i64, }
    PowerSettings { available: bool, #[serde(deserialize_with = "list")] rows: Vec<PowerRow>, }
    EdidPreset { id: String, label: String, max_res: String, max_hz: u32, audio: bool, }
    EdidStatus { supported: bool, #[serde(deserialize_with = "list")] presets: Vec<EdidPreset>, selected: String, chip: String, writing: bool, pending: String, progress: u32, error: String, }
    UsbIdentity { id: String, label: String, audio: bool, absolute: bool, }
    UsbIdentityStatus { #[serde(deserialize_with = "list")] identities: Vec<UsbIdentity>, kbm: String, audio: String, profile: String, }
    MenuSection { id: String, title: String, kind: String, }
    InfoRow { label: String, value: String, level: String, }

    Guest {
        id: String,
        email: String,
        label: String,
        local: bool,
        role: String,
        require_consent: bool,
        expires_at: i64,
        live: bool,
        session: String,
        status: String,
        access: String,
    }
    GuestList { #[serde(deserialize_with = "list")] guests: Vec<Guest>, live: u32, free_limit: u32, paid: bool, }
    GuestInvite { email: String, policy: GuestPolicy, /** Seconds from now; 0 has no end. */ expires_in: i64, require_consent: bool, }
    /// What a guest may do; `guests::policy` makes it.
    GuestPolicy { caps: u32, usb: GuestUsb, }
    GuestUsb { allow_hid: bool, allow_pen_tablet: bool, allow_audio: bool, allow_mass_storage: bool, allow_other: bool, }
    InviteResult { invite_url: String, mail_sent: bool, }
    BenchStatus { active_backend: String, #[serde(deserialize_with = "list")] available_backends: Vec<String>, #[serde(deserialize_with = "list")] listed_backends: Vec<String>, /** What the host encodes on. */ gpu: String, }
    BenchSwitch { switch_ms: f64, stop_ms: f64, start_ms: f64, }
    /// In percent; `gpu` by the part of it that works.
    HostLoad { cpu: f64, streamer_cpu: f64, gpu: std::collections::BTreeMap<String, f64>, streamer_gpu: std::collections::BTreeMap<String, f64>, }
    PassthroughStatus { available: bool, platform: String, broker_alive: bool, listen_port: u16, configured_port: u16, #[serde(deserialize_with = "list")] sessions: Vec<String>, broker_error: String, driver_hint: String, }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelButton {
    Power,
    Reset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interface {
    Ethernet,
    Wifi,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_lists_and_missing_fields_read_as_empty() {
        let info: DeviceInfo = serde_json::from_str(r#"{"devices":null,"agent_os":"windows"}"#).unwrap();
        assert!(info.devices.is_empty() && info.usb_endpoints.is_none());
    }

    #[test]
    fn a_script_is_read_in_capitals_too() {
        let all: Vec<Script> = serde_json::from_str(r#"[{"Path":"/a.star","Name":"A","Description":"B"},{"path":"/c.star","name":"C","desc":"D"}]"#).unwrap();
        assert_eq!(all.iter().map(|s| [&s.path, &s.name, &s.description].map(String::as_str)).collect::<Vec<_>>(), [["/a.star", "A", "B"], ["/c.star", "C", "D"]]);
    }

    #[test]
    fn unset_options_are_not_sent() {
        let start = DeviceStart { device: "keyboard".into(), ..Default::default() };
        let sent = serde_json::to_value(start).unwrap();
        assert!(sent.get("port").is_none() && sent.get("type").is_none());
        assert_eq!(sent["read_only"], false);
        assert_eq!(serde_json::to_value(SyncRequest::default()).unwrap(), serde_json::json!({}));
    }
}
