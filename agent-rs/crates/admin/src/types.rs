//! What the engine tells and takes. Names on the wire are the Go agent's.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Utc};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Go writes an empty list as `null`.
fn or_default<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(from: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

/// Sunshine's page writes numbers and flags as text.
fn or_text<'de, D: Deserializer<'de>, T: DeserializeOwned + std::str::FromStr>(from: D) -> Result<T, D::Error> {
    match Value::deserialize(from)? {
        Value::String(text) => text.trim().to_lowercase().parse().map_err(|_| serde::de::Error::custom("neither a number nor a flag")),
        value => T::deserialize(value).map_err(serde::de::Error::custom),
    }
}

/// Go writes "never" as the year 1.
fn real_time<'de, D: Deserializer<'de>>(from: D) -> Result<Option<DateTime<Utc>>, D::Error> {
    Ok(Option::<DateTime<Utc>>::deserialize(from)?.filter(|t| t.year() > 1))
}

/// The part of the engine's settings the window shows. Go's struct has no
/// JSON names, so they are its field names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Config {
    pub listen_host: String,
    #[serde(rename = "HTTPPort")]
    pub http_port: u16,
    #[serde(rename = "TLSPort")]
    pub tls_port: u16,
    #[serde(rename = "TLSEnabled")]
    pub tls_enabled: Option<bool>,
    #[serde(rename = "TailscaleControlURL")]
    pub tailscale_control_url: String,
    pub master_key: String,
    pub sunshine_port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen_host: "0.0.0.0".into(),
            http_port: 8080,
            tls_port: 8443,
            tls_enabled: None,
            tailscale_control_url: String::new(),
            master_key: String::new(),
            sunshine_port: 47990,
        }
    }
}

impl Config {
    pub fn https(&self) -> bool {
        self.tls_enabled.unwrap_or(true)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entitlement {
    pub linked: bool,
    pub tier: String,
    #[serde(deserialize_with = "real_time")]
    pub expires_at: Option<DateTime<Utc>>,
    pub active_backend: String,
    pub vibepollo_available: bool,
    pub vibepollo_staged: bool,
    pub vibepollo_version: String,
    pub vibepollo_update_in_progress: bool,
    pub rubylight_available: bool,
    pub rubylight_staged: bool,
    pub rubylight_version: String,
    pub rubylight_update_in_progress: bool,
    pub punktfunk_available: bool,
    pub punktfunk_staged: bool,
    pub punktfunk_version: String,
    pub punktfunk_update_in_progress: bool,
    pub sunshine_updatable: bool,
    pub sunshine_version: String,
    pub sunshine_update_in_progress: bool,
    pub rustshine_staged: bool,
    pub rustshine_version: String,
    pub rustshine_update_in_progress: bool,
    pub rustshine_available_version: String,
    pub rustshine_update_offer: bool,
    pub webrtc_enabled: bool,
    pub webtransport_enabled: bool,
    pub link_in_progress: bool,
    pub download_in_progress: bool,
    pub download_name: String,
    /// 0 to 1; negative while the size is unknown.
    pub progress: f64,
    pub last_error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Certificate {
    pub hostname: String,
    #[serde(rename = "letsEncrypt")]
    pub trusted: bool,
    #[serde(rename = "expiresAt", deserialize_with = "real_time")]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(rename = "lastError")]
    pub last_error: String,
    #[serde(rename = "tailnetHostname")]
    pub tailnet_hostname: String,
    #[serde(rename = "tailnetHttpsOff")]
    pub tailnet_https_off: bool,
    #[serde(rename = "tailnetHttpsEnableUrl")]
    pub tailnet_enable_url: String,
    #[serde(rename = "deviceNamesOff")]
    pub device_names_off: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Peer {
    pub host_name: String,
    #[serde(rename = "DNSName")]
    pub dns_name: String,
    #[serde(rename = "IP4")]
    pub ip4: String,
    pub user_login: String,
    pub online: bool,
    pub active: bool,
    pub relay: String,
    pub cur_addr: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Tailscale {
    pub running: bool,
    pub logged_in: bool,
    pub backend: String,
    #[serde(rename = "AuthURL")]
    pub auth_url: String,
    #[serde(rename = "Self")]
    pub me: Peer,
    #[serde(deserialize_with = "or_default")]
    pub peers: Vec<Peer>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct License {
    pub identifier: String,
    pub status: String,
    pub tier: String,
    pub on_this_device: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub logged_in: bool,
    pub email: String,
    #[serde(deserialize_with = "or_default")]
    pub licenses: Vec<License>,
    pub login_in_progress: bool,
    pub rebind_in_progress: bool,
    pub last_error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dongle {
    #[serde(rename = "fw")]
    pub firmware: String,
    pub attached: bool,
    pub usb_configured: bool,
    pub error: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usb {
    pub available: bool,
    pub broker_alive: bool,
    pub stub_driver: bool,
    pub vhci_driver: bool,
    pub listen_port: u16,
    pub configured_port: u16,
    #[serde(deserialize_with = "or_default")]
    pub sessions: Vec<String>,
    pub broker_error: String,
    pub broker_last_exit: String,
    pub driver_hint: String,
    pub attach_granted: bool,
    pub consent_given: bool,
    pub dongle: Option<Dongle>,
}

bitflags::bitflags! {
    /// What somebody who is not the owner may do here.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Caps: u32 {
        const VIEW = 0x0001;
        const AUDIO = 0x0002;
        const INPUT = 0x0004;
        const PEN = 0x0008;
        const GAMEPAD = 0x0010;
        const CLIPBOARD_IN = 0x0020;
        const CLIPBOARD_OUT = 0x0040;
        const FILES = 0x0080;
        const USB = 0x0100;
        const DISKS = 0x0200;
        const DISPLAY = 0x0400;
        const VIDEO_SETTINGS = 0x0800;
        const DISPLAY_MAIN = 0x1000;
        const DISPLAY_EXCLUSIVE = 0x2000;
        // Rights of a later engine survive an edit here.
        const _ = !0;
    }
}

impl Serialize for Caps {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.bits().serialize(to)
    }
}

impl<'de> Deserialize<'de> for Caps {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        u32::deserialize(from).map(Self::from_bits_retain)
    }
}

/// Kinds of real USB devices that may be passed through.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsbPolicy {
    pub allow_hid: bool,
    pub allow_pen_tablet: bool,
    pub allow_audio: bool,
    pub allow_mass_storage: bool,
    pub allow_other: bool,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub allowed_vid_pids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub caps: Caps,
    pub usb: UsbPolicy,
}

impl Policy {
    pub fn viewer() -> Self {
        Self { caps: Caps::VIEW | Caps::AUDIO, usb: UsbPolicy::default() }
    }

    pub fn operator() -> Self {
        let caps = Caps::VIEW | Caps::AUDIO | Caps::INPUT | Caps::CLIPBOARD_IN | Caps::CLIPBOARD_OUT;
        Self { caps, usb: UsbPolicy { allow_hid: true, ..Default::default() } }
    }

    /// Everything but owning the computer.
    pub fn technician() -> Self {
        let usb = UsbPolicy { allow_hid: true, allow_pen_tablet: true, allow_audio: true, allow_mass_storage: true, allow_other: true, ..Default::default() };
        Self { caps: Caps::from_bits_retain(0x3fff), usb }
    }

    /// The film studios' rules (TPN): nothing can be carried in or out.
    pub fn studio() -> Self {
        let caps = Caps::VIEW | Caps::AUDIO | Caps::INPUT | Caps::PEN | Caps::DISPLAY;
        Self { caps, usb: UsbPolicy { allow_hid: true, allow_pen_tablet: true, ..Default::default() } }
    }
}

/// Access somebody was given: with a token made here, or by e-mail.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Share {
    pub id: String,
    pub label: String,
    pub email: String,
    pub role: String,
    pub policy: Option<Policy>,
    pub local: bool,
    pub local_secret: String,
    pub require_consent: bool,
    /// Unix seconds; 0 is never.
    pub expires_at: i64,
    pub created_at: i64,
    pub revoked_at: i64,
    pub last_seen_at: i64,
    /// How somebody invited by e-mail gets here.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub network: String,
    /// The Moonlight certificates paired with it, which end when it does.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub fingerprints: Vec<String>,
}

impl Share {
    pub fn name(&self) -> &str {
        [&self.label, &self.email, &self.id].into_iter().find(|n| !n.is_empty()).map_or("", |n| n)
    }

    pub fn expired(&self, now: i64) -> bool {
        self.expires_at != 0 && self.expires_at <= now
    }

    pub fn live(&self, now: i64) -> bool {
        self.revoked_at == 0 && !self.expired(now)
    }

    /// Older shares have a role in place of rights.
    pub fn rights(&self) -> Policy {
        self.policy.clone().unwrap_or_else(|| match self.role.as_str() {
            "technician" => Policy::technician(),
            "operator" => Policy::operator(),
            _ => Policy::viewer(),
        })
    }

    /// What the holder enters as the access token.
    pub fn token(&self) -> Option<String> {
        (self.local && !self.local_secret.is_empty()).then(|| format!("usbloc1.{}.{}", self.id, self.local_secret))
    }
}

/// Somebody with such access who is connected or waits to be let in.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guest {
    pub share_id: String,
    pub label: String,
    pub email: String,
    pub role: String,
    pub local: bool,
    pub state: String,
    pub started_at: Option<DateTime<Utc>>,
}

impl Guest {
    pub fn name(&self) -> &str {
        [&self.label, &self.email, &self.share_id].into_iter().find(|n| !n.is_empty()).map_or("", |n| n)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Budget {
    pub used: u32,
    pub limit: u32,
    pub paid: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Security {
    /// There is an administrator PIN.
    pub configured: bool,
    pub always_require: bool,
    pub disable_master_remote: bool,
}

/// A client paired by the Moonlight protocol.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Moonlight {
    pub name: String,
    pub uuid: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    #[serde(deserialize_with = "or_default")]
    pub monitors: Vec<String>,
    pub streaming: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    #[serde(rename = "do")]
    pub start: String,
    pub undo: String,
    #[serde(deserialize_with = "or_text")]
    pub elevated: bool,
}

/// What a client can start here. Unknown keys of a streamer stay as they are.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct HostApp {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cmd: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub working_dir: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image_path: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub detached: Vec<String>,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub prep_cmd: Vec<Step>,
    #[serde(deserialize_with = "or_text")]
    pub elevated: bool,
    #[serde(deserialize_with = "or_text")]
    pub auto_detach: bool,
    #[serde(deserialize_with = "or_text")]
    pub wait_all: bool,
    #[serde(deserialize_with = "or_text")]
    pub exit_timeout: u32,
    #[serde(deserialize_with = "or_text")]
    pub exclude_global_prep_cmd: bool,
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

impl Default for HostApp {
    fn default() -> Self {
        Self {
            name: String::new(),
            cmd: String::new(),
            working_dir: String::new(),
            image_path: String::new(),
            detached: Vec::new(),
            prep_cmd: Vec::new(),
            elevated: false,
            auto_detach: true,
            wait_all: true,
            exit_timeout: 5,
            exclude_global_prep_cmd: false,
            other: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    pub kind: String,
    pub mode: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentUpdate {
    pub active: bool,
    pub applying: bool,
    pub done: u64,
    pub total: u64,
    pub error: String,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub prerelease: bool,
}

/// A text in each language of the window.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Said {
    pub en: String,
    pub es: String,
    pub uk: String,
}

impl Said {
    pub fn get(&self, language: &str) -> &str {
        let own = match language {
            "es" => &self.es,
            "uk" => &self.uk,
            _ => &self.en,
        };
        if own.is_empty() { &self.en } else { own }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewsPoint {
    pub title: Said,
    pub body: Said,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewsItem {
    /// Whom it is for: `free`, `pro`, `enterprise`, `opensource`, `beta`…
    pub kind: String,
    pub points: Vec<NewsPoint>,
}

/// What is new in a version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct News {
    pub version: String,
    pub date: String,
    pub items: Vec<NewsItem>,
}

/// What a system wants to be asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Permissions {
    pub input: bool,
    pub screen: bool,
    /// `None` where there is nothing to allow.
    pub priority: Option<bool>,
    pub virtual_display: Option<bool>,
    /// KDE.
    pub one_picture: Option<bool>,
    pub firewall: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_go_writes() {
        let config: Config = serde_json::from_str(r#"{"ListenHost":"0.0.0.0","HTTPPort":9090,"TLSPort":8443,"TLSEnabled":null,"MasterKey":"k","AccountToken":"t"}"#).unwrap();
        assert_eq!((config.http_port, config.https(), config.master_key.as_str()), (9090, true, "k"));
        let status: Tailscale = serde_json::from_str(r#"{"Running":true,"LoggedIn":true,"Self":{"DNSName":"pc.tail.ts.net.","IP4":"100.64.0.1"},"Peers":null}"#).unwrap();
        assert_eq!((status.me.ip4.as_str(), status.peers.len()), ("100.64.0.1", 0));
        let paid: Entitlement = serde_json::from_str(r#"{"linked":true,"tier":"free","expires_at":"0001-01-01T00:00:00Z","progress":-1}"#).unwrap();
        assert_eq!(paid.expires_at, None);
        let certificate: Certificate = serde_json::from_str(r#"{"hostname":"x","letsEncrypt":true,"expiresAt":"2027-01-01T00:00:00.123+02:00"}"#).unwrap();
        assert!(certificate.trusted && certificate.expires_at.is_some());
    }

    #[test]
    fn an_app_keeps_what_only_the_streamer_knows() {
        let text = r#"{"name":"Steam","detached":["steam://open/bigpicture"],"prep-cmd":[{"do":"a","undo":"b"}],"virtual-display":true}"#;
        let app: HostApp = serde_json::from_str(text).unwrap();
        assert!(app.auto_detach && app.wait_all && app.exit_timeout == 5);
        let written = serde_json::to_value(&app).unwrap();
        assert_eq!((&written["virtual-display"], &written["prep-cmd"][0]["do"]), (&Value::Bool(true), &Value::from("a")));
        assert_eq!(written.get("cmd"), None);
    }

    #[test]
    fn rights_of_a_later_engine_survive() {
        let policy: Policy = serde_json::from_str(r#"{"caps":32769,"usb":{"allow_hid":true,"allowed_vid_pids":["0529:0001"]}}"#).unwrap();
        let written = serde_json::to_value(&policy).unwrap();
        assert_eq!((&written["caps"], &written["usb"]["allowed_vid_pids"][0]), (&Value::from(32769), &Value::from("0529:0001")));
    }

    #[test]
    fn a_token_is_what_the_client_reads() {
        let share = Share { id: "a1".into(), local: true, local_secret: "ff".into(), ..Default::default() };
        assert_eq!(share.token().as_deref(), Some("usbloc1.a1.ff"));
        assert_eq!(Share { local: false, ..share }.token(), None);
    }

    #[test]
    fn a_share_ends_at_its_time() {
        let share = Share { expires_at: 100, ..Default::default() };
        assert!(share.live(99) && share.expired(100) && !share.live(100));
        assert!(!Share { revoked_at: 5, ..Default::default() }.live(1));
    }
}
