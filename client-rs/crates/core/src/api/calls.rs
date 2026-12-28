//! One method per endpoint.

use std::{sync::{Arc, atomic::{AtomicU64, Ordering}}, time::{Duration, Instant}};

use futures_util::StreamExt;
use reqwest::{Body, Method};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::{AgentClient, ApiError, segment, types::*, with_query};
use crate::crypto;

type Result<T> = std::result::Result<T, ApiError>;

/// How long a KVM is given to rebuild its USB devices, and how often it is asked.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(30);
const SETTLE_POLL: Duration = Duration::from_millis(500);
/// A large image over a slow network.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(12 * 3600);
const SCAN_TIMEOUT: Duration = Duration::from_secs(40);
/// The agent answers an invitation after bringing up the guest network.
const INVITE_TIMEOUT: Duration = Duration::from_secs(150);
/// Finding the controls on a large picture takes a KVM 20 seconds.
const MCP_TIMEOUT: Duration = Duration::from_secs(60);
/// Some streamers take a minute to start, and an older agent downloads the
/// picture first.
const BENCH_TIMEOUT: Duration = Duration::from_secs(240);

#[derive(Deserialize)]
struct Devices {
    #[serde(default)]
    devices: Option<Vec<SystemDevice>>,
}

impl AgentClient {
    /// Introduces this client. The payload can hold a PIN and a Tailscale key,
    /// so it is encrypted with the access token.
    pub async fn sync(&self, payload: &SyncRequest) -> Result<SyncResponse> {
        let key = crypto::derive_agent_key(&self.0.credentials.secret);
        let sealed = crypto::seal(&key, &serde_json::to_vec(payload).expect("plain data"));
        let body = json!({"payload": sealed.ciphertext, "iv": sealed.nonce, "timestamp": chrono::Utc::now().timestamp()});
        let response: SyncResponse = self.post("/api/auth/sync", &body).await?;
        if response.access_caps != 0 {
            self.0.capabilities.store(response.access_caps, Ordering::Relaxed);
        }
        Ok(response)
    }

    pub async fn metrics(&self) -> Result<HostMetrics> {
        self.get("/api/host/metrics").await
    }

    /// Hands a pairing PIN to the streamer. A scoped token's certificate is
    /// bound to its share, so the agent has to know it.
    pub async fn submit_pin(&self, pin: &str, fingerprint: &str) -> Result<()> {
        if self.0.credentials.token_id.is_some() {
            self.act("/api/guest/moonlight-pair", &json!({"pin": pin, "fingerprint": fingerprint})).await
        } else {
            // Sealed: with the PIN somebody else in the network could pair.
            let order = SyncRequest { moonlight_pin: pin.to_owned(), moonlight_client: fingerprint.to_owned(), ..Default::default() };
            match self.sync(&order).await?.sunshine_status.as_str() {
                "paired" | "pin_accepted" => Ok(()),
                status => Err(ApiError::Refused { status: 200, message: format!("The streamer did not take the PIN ({status}).") }),
            }
        }
    }

    // Devices
    pub async fn device_info(&self) -> Result<DeviceInfo> {
        self.get("/api/device/info").await
    }
    /// Makes `devices` the machine's whole device set; anything left out stops.
    /// Without `merge` a KVM keeps its setup network.
    pub async fn replace_devices(&self, devices: &[DeviceStart]) -> Result<()> {
        self.act("/api/device/start", &json!({"merge": false, "devices": devices})).await
    }
    /// Adds `devices` to what is connected.
    pub async fn add_devices(&self, devices: &[DeviceStart]) -> Result<()> {
        self.act("/api/device/start", &json!({"merge": true, "devices": devices})).await
    }
    /// What is connected once the last change is done: a KVM makes it after it has answered.
    pub async fn settled_devices(&self) -> Result<DeviceInfo> {
        let (start, mut waited) = (Instant::now(), false);
        loop {
            match self.device_info().await {
                Ok(info) if !info.mount_in_progress => {
                    let failed = waited && !info.last_mount_error.is_empty();
                    return if failed { Err(ApiError::Refused { status: 200, message: info.last_mount_error }) } else { Ok(info) };
                }
                Ok(info) if start.elapsed() > SETTLE_TIMEOUT => return Ok(info),
                Err(error) if start.elapsed() > SETTLE_TIMEOUT || !matches!(error, ApiError::Unreachable(_)) => return Err(error),
                _ => waited = true,
            }
            tokio::time::sleep(SETTLE_POLL).await;
        }
    }
    pub async fn stop_all_devices(&self) -> Result<()> {
        self.send::<Value>(self.request(Method::POST, "/api/device/stop", Vec::new())).await.map(drop)
    }
    pub async fn passthrough_status(&self) -> Result<PassthroughStatus> {
        self.get("/api/usb/passthrough/status").await
    }
    /// The machine gets ready for a device of this computer.
    pub async fn open_passthrough(&self) -> Result<PassthroughStatus> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Opened {
            listen_port: u16,
            broker: PassthroughStatus,
        }
        let Opened { listen_port, broker } = self.post("/api/usb/passthrough/session", &json!({"action": "start"})).await?;
        Ok(PassthroughStatus { listen_port, ..broker })
    }
    pub async fn install_passthrough(&self) -> Result<()> {
        self.act("/api/usb/passthrough/install", &json!({})).await
    }

    // Video and sound
    pub async fn video_info(&self) -> Result<VideoInfo> {
        self.get("/api/video/info").await
    }
    pub async fn monitors(&self) -> Result<Vec<SystemDevice>> {
        Ok(self.get::<Devices>("/api/video/devices").await?.devices.unwrap_or_default())
    }
    pub async fn select_monitor(&self, path: &str) -> Result<()> {
        self.act("/api/video/set_device", &json!({"device": path, "pixel_format": ""})).await
    }
    pub async fn set_fec(&self, percent: u8, auto: bool) -> Result<()> {
        self.act("/api/video/fec", &json!({"percent": percent, "auto": auto})).await
    }
    pub async fn begin_video_session(&self) -> Result<()> {
        self.act("/api/video/session_start", &json!({})).await
    }
    pub async fn end_video_session(&self) -> Result<()> {
        self.act("/api/video/session_end", &json!({})).await
    }
    pub async fn add_virtual_display(&self, display: &VirtualDisplay) -> Result<()> {
        self.act("/api/video/virtual_displays", display).await
    }
    pub async fn remove_virtual_display(&self, id: &str) -> Result<()> {
        self.delete(&format!("/api/video/virtual_displays/{}", segment(id))).await
    }
    pub async fn set_virtual_display_primary(&self, id: &str, primary: bool) -> Result<()> {
        self.act(&format!("/api/video/virtual_displays/{}/primary", segment(id)), &json!({"primary": primary})).await
    }
    pub async fn set_monitor_enabled(&self, monitor_id: &str, enabled: bool) -> Result<()> {
        self.act("/api/video/monitors/enabled", &json!({"monitor_id": monitor_id, "enabled": enabled})).await
    }
    pub async fn set_monitor_primary(&self, monitor_id: &str) -> Result<()> {
        self.act("/api/video/monitors/primary", &json!({"monitor_id": monitor_id})).await
    }
    pub async fn audio_info(&self) -> Result<AudioInfo> {
        self.get("/api/audio/info").await
    }
    pub async fn audio_devices(&self) -> Result<Vec<SystemDevice>> {
        Ok(self.get::<Devices>("/api/audio/devices").await?.devices.unwrap_or_default())
    }
    pub async fn select_audio(&self, path: &str) -> Result<()> {
        self.act("/api/audio/start", &json!({"device_path": path})).await
    }

    // Storage
    pub async fn drives(&self) -> Result<DriveList> {
        self.get("/api/drives/local").await
    }
    /// Copies an image to the KVM's card. `sent` counts what has gone out.
    /// It is read twice: its hash is signed, so that nobody on the way can put
    /// another image in its place.
    pub async fn upload_image(&self, name: &str, mut file: tokio::fs::File, size: u64, sent: Arc<AtomicU64>) -> Result<()> {
        const PATH: &str = "/api/iso/upload";
        const PIECE: usize = 256 << 10;
        let boundary = hex::encode(rand::random::<[u8; 16]>());
        let quoted = name.replace('"', "%22").replace('\r', "%0D").replace('\n', "%0A");
        let head = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{quoted}\"\r\nContent-Type: application/octet-stream\r\n\r\n");
        let tail = format!("\r\n--{boundary}--\r\n");
        let unreadable = |error: std::io::Error| ApiError::Refused { status: 0, message: format!("The image cannot be read: {error}") };
        let mut hash = Sha256::new_with_prefix(&head);
        let mut piece = vec![0; PIECE];
        loop {
            match file.read(&mut piece).await.map_err(unreadable)? {
                0 => break,
                read => hash.update(&piece[..read]),
            }
        }
        let uri = format!("{PATH}?_sha256={}", hex::encode(hash.chain_update(&tail).finalize()));
        file.rewind().await.map_err(unreadable)?;
        let length = (head.len() + tail.len()) as u64 + size;
        let pieces = futures_util::stream::try_unfold((file, sent), |(mut file, sent)| async move {
            let mut piece = vec![0; PIECE];
            let read = file.read(&mut piece).await?;
            piece.truncate(read);
            sent.fetch_add(read as u64, Ordering::Relaxed);
            Ok::<_, std::io::Error>((read > 0).then_some((piece, (file, sent))))
        });
        let whole = futures_util::stream::iter([Ok(head.into_bytes())]).chain(pieces).chain(futures_util::stream::iter([Ok(tail.into_bytes())]));
        let request = self.signed(Method::POST, &uri, &[]).header("X-File-Size", size).timeout(UPLOAD_TIMEOUT);
        let request = request.header("Content-Type", format!("multipart/form-data; boundary={boundary}")).header("Content-Length", length).body(Body::wrap_stream(whole));
        self.send::<Value>(request).await.map(drop)
    }
    pub async fn delete_image(&self, name: &str) -> Result<()> {
        self.act("/api/iso/delete", &json!({"filename": name})).await
    }
    pub async fn snapshots(&self) -> Result<Vec<Snapshot>> {
        #[derive(Deserialize)]
        struct Snapshots {
            #[serde(default)]
            snapshots: Option<Vec<Snapshot>>,
        }
        Ok(self.post::<Snapshots>("/api/backup/get_snapshots", &json!({})).await?.snapshots.unwrap_or_default())
    }

    // Front panel
    pub async fn leds(&self) -> Result<Leds> {
        self.get("/api/pcpanel/leds").await
    }
    /// Zero holds the button for the agent's default short press.
    pub async fn press(&self, button: PanelButton, hold: Duration) -> Result<()> {
        self.act("/api/pcpanel/button", &json!({"button": button, "duration_ms": hold.as_millis() as u64})).await
    }

    // Scripts
    pub async fn scripts(&self) -> Result<Vec<Script>> {
        Ok(self.get::<Option<_>>("/api/scripts/list").await?.unwrap_or_default())
    }
    pub async fn script_statuses(&self) -> Result<Vec<ScriptStatus>> {
        Ok(self.get::<Option<_>>("/api/scripts/status").await?.unwrap_or_default())
    }
    /// Output lines from `offset` on.
    pub async fn script_log(&self, path: &str, offset: usize) -> Result<ScriptLog> {
        self.get(&with_query("/api/scripts/log", &[("path", path), ("offset", &offset.to_string())])).await
    }
    pub async fn script_content(&self, path: &str) -> Result<String> {
        match self.get(&with_query("/api/scripts/read", &[("path", path)])).await? {
            Value::String(text) => Ok(text),
            Value::Object(map) if map["content"].is_string() => Ok(map["content"].as_str().unwrap_or_default().to_owned()),
            _ => Err(ApiError::Malformed("no script text".into())),
        }
    }
    pub async fn save_script(&self, path: &str, content: &str) -> Result<()> {
        self.act("/api/scripts/write", &json!({"path": path, "content": content})).await
    }
    pub async fn run_script(&self, path: &str) -> Result<()> {
        self.act("/api/scripts/run", &json!({"path": path})).await
    }
    pub async fn stop_script(&self, path: &str) -> Result<()> {
        self.act("/api/scripts/stop", &json!({"path": path})).await
    }
    pub async fn delete_script(&self, path: &str) -> Result<()> {
        self.act("/api/scripts/delete", &json!({"path": path})).await
    }

    // KVM settings
    pub async fn network(&self) -> Result<NetworkStatus> {
        self.get("/api/network/status").await
    }
    pub async fn set_ip(&self, interface: Interface, config: &IpConfig) -> Result<()> {
        let uri = match interface {
            Interface::Ethernet => "/api/network/ethernet",
            Interface::Wifi => "/api/network/wifi/ip",
        };
        self.act(uri, config).await
    }
    pub async fn scan_wifi(&self) -> Result<Vec<WifiNetwork>> {
        let request = self.request(Method::POST, "/api/network/wifi/scan", b"{}".into()).timeout(SCAN_TIMEOUT);
        Ok(self.send::<Option<_>>(request).await?.unwrap_or_default())
    }
    pub async fn join_wifi(&self, ssid: &str, password: &str) -> Result<()> {
        self.act("/api/network/wifi/connect", &json!({"ssid": ssid, "password": password})).await
    }
    pub async fn leave_wifi(&self, forget: bool) -> Result<()> {
        self.act("/api/network/wifi/disconnect", &json!({"forget": forget})).await
    }
    pub async fn events(&self, limit: u32) -> Result<Vec<KvmEvent>> {
        Ok(self.get::<Option<_>>(&with_query("/api/events", &[("limit", &limit.to_string())])).await?.unwrap_or_default())
    }
    pub async fn sd_card(&self) -> Result<SdCard> {
        self.get("/api/settings/sdcard").await
    }
    pub async fn format_sd_card(&self) -> Result<()> {
        self.act("/api/settings/sdcard/format", &json!({"confirm": "FORMAT"})).await
    }
    pub async fn set_snapshot_timing(&self, timing: &SnapshotTiming) -> Result<()> {
        self.act("/api/settings/sdcard/snapshots", timing).await
    }
    pub async fn power_settings(&self) -> Result<PowerSettings> {
        self.get("/api/settings/power").await
    }
    pub async fn set_power_setting(&self, key: &str, value: i64) -> Result<()> {
        self.act("/api/settings/power", &json!({"key": key, "value": value})).await
    }
    pub async fn settings_menu(&self) -> Result<Vec<MenuSection>> {
        #[derive(Deserialize)]
        struct Menu {
            #[serde(default)]
            sections: Option<Vec<MenuSection>>,
        }
        Ok(self.get::<Menu>("/api/settings/menu").await?.sections.unwrap_or_default())
    }
    pub async fn settings_rows(&self, section: &str) -> Result<Vec<InfoRow>> {
        #[derive(Deserialize)]
        struct Rows {
            #[serde(default)]
            rows: Option<Vec<InfoRow>>,
        }
        Ok(self.get::<Rows>(&with_query("/api/settings/section", &[("id", section)])).await?.rows.unwrap_or_default())
    }
    pub async fn update_status(&self) -> Result<UpdateStatus> {
        self.get("/api/settings/update").await
    }
    pub async fn check_update(&self) -> Result<()> {
        self.act("/api/settings/update/check", &json!({})).await
    }
    pub async fn reboot(&self) -> Result<()> {
        self.act("/api/settings/reboot", &json!({})).await
    }
    pub async fn commit_update(&self) -> Result<()> {
        self.act("/api/settings/update/commit", &json!({})).await
    }
    /// Without an auth key the answer carries the login page to open.
    pub async fn tailscale_sign_in(&self, auth_key: &str) -> Result<TailscaleStatus> {
        let token = String::from_utf8_lossy(&self.0.credentials.secret);
        self.post("/api/auth/tailscale/register", &json!({"device_token": token, "auth_key": auth_key})).await
    }
    pub async fn tailscale_sign_out(&self) -> Result<()> {
        self.act("/api/auth/tailscale/logout", &json!({})).await
    }
    pub async fn tailscale(&self) -> Result<TailscaleStatus> {
        self.get("/api/auth/tailscale/status").await
    }
    pub async fn edid(&self) -> Result<EdidStatus> {
        self.get("/api/device/edid?async=1").await
    }
    pub async fn set_edid(&self, id: &str, high_refresh: bool) -> Result<()> {
        let mut body = json!({"id": id});
        if high_refresh {
            body["high_refresh"] = true.into();
        }
        self.act("/api/device/edid?async=1", &body).await
    }
    pub async fn set_usb_identity(&self, keyboard: &str, audio: &str, profile: &str) -> Result<()> {
        let mut body = json!({"kbm": keyboard, "audio": audio});
        if !profile.is_empty() {
            body["profile"] = profile.into();
        }
        self.act("/api/device/usb_identity", &body).await
    }
    pub async fn usb_identity(&self) -> Result<UsbIdentityStatus> {
        self.get("/api/device/usb_identity").await
    }

    // For AI assistants
    /// Passes a request of the Model Context Protocol on, as it is, and the
    /// answer back.
    pub async fn mcp(&self, request: Vec<u8>) -> Result<Vec<u8>> {
        let response = self.request(Method::POST, "/api/mcp", request).timeout(MCP_TIMEOUT).send().await?;
        let status = response.status();
        let body = response.bytes().await?.to_vec();
        match status.as_u16() {
            // What was wrong with a request is an answer, too.
            _ if serde_json::from_slice::<Value>(&body).is_ok_and(|v| v["jsonrpc"].is_string()) => Ok(body),
            401 => Err(ApiError::Unauthorized),
            404 | 501 => Err(ApiError::Unsupported),
            status => Err(ApiError::Refused { status, message: format!("The agent answered HTTP {status}.") }),
        }
    }

    // Benchmark
    async fn act_slowly<T: serde::de::DeserializeOwned>(&self, uri: &str, body: Value) -> Result<T> {
        self.send(self.request(Method::POST, uri, body.to_string().into()).timeout(BENCH_TIMEOUT)).await
    }
    pub async fn bench_status(&self) -> Result<BenchStatus> {
        self.get("/api/bench/status").await
    }
    /// Stops the streamer that runs and starts this one, even if it is the same.
    pub async fn bench_streamer(&self, kind: &str) -> Result<BenchSwitch> {
        self.act_slowly("/api/bench/backend", json!({"kind": kind})).await
    }
    pub async fn bench_prepare(&self) -> Result<()> {
        self.act_slowly::<Value>("/api/bench/prepare", json!({})).await.map(drop)
    }
    pub async fn bench_picture(&self, fps: u32) -> Result<()> {
        self.act_slowly::<Value>("/api/bench/video/start", json!({"fps": fps})).await.map(drop)
    }
    pub async fn bench_picture_stops(&self) -> Result<()> {
        self.act_slowly::<Value>("/api/bench/video/stop", json!({})).await.map(drop)
    }
    pub async fn bench_load(&self) -> Result<()> {
        self.act("/api/bench/load/start", &json!({})).await
    }
    pub async fn bench_load_stops(&self) -> Result<Vec<HostLoad>> {
        #[derive(Deserialize)]
        struct Load {
            #[serde(default)]
            samples: Option<Vec<HostLoad>>,
        }
        Ok(self.post::<Load>("/api/bench/load/stop", &json!({})).await?.samples.unwrap_or_default())
    }
    /// The machine's clock, in microseconds since 1970. Without the usual
    /// envelope, to be quick.
    pub async fn bench_time(&self) -> Result<i64> {
        let answer: Value = self.request(Method::GET, "/api/bench/time", Vec::new()).send().await?.json().await?;
        answer["us"].as_i64().filter(|us| *us > 0).ok_or(ApiError::Unsupported)
    }

    /// How this machine enters text that the streamer cannot: with the keys
    /// of its layout, or pasted.
    pub async fn paste_text(&self, pastes: bool) -> Result<()> {
        self.act("/api/keyboard/text_mode", &json!({"mode": if pastes { "clipboard" } else { "keys" }})).await
    }

    // Sharing
    pub async fn guests(&self) -> Result<GuestList> {
        self.get("/api/guests").await
    }
    pub async fn invite(&self, invite: &GuestInvite) -> Result<InviteResult> {
        let body = serde_json::to_vec(invite).expect("plain data");
        self.send(self.request(Method::POST, "/api/guests", body).timeout(INVITE_TIMEOUT)).await
    }
    pub async fn revoke_guest(&self, id: &str) -> Result<()> {
        self.delete(&format!("/api/guests/{}", segment(id))).await
    }
    pub async fn end_guest_session(&self, id: &str) -> Result<()> {
        self.act(&format!("/api/guests/{}/end", segment(id)), &json!({})).await
    }
    pub async fn answer_guest(&self, id: &str, allow: bool) -> Result<()> {
        self.act(&format!("/api/guests/{}/decide", segment(id)), &json!({"allow": allow})).await
    }
}
