//! `config.yaml`, in the format of the Go agent: either one can go on with
//! the other's file.

use std::{collections::BTreeMap, fs, io::ErrorKind, path::{Path, PathBuf}, sync::OnceLock};

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;

use crate::files;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("the settings cannot be read or written: {0}")]
    File(#[from] std::io::Error),
    #[error("the settings file is damaged: {0}")]
    Format(#[from] serde_yaml_ng::Error),
}

/// What the NVIDIA driver can be told about saving power.
pub const POWER_MODES: [&str; 5] = ["max", "consistent", "adaptive", "optimal", "driver"];

/// What is not set has its default, which later versions may change: such
/// settings are options, with a method that gives the value in effect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub app_name: String,
    pub listen_host: String,
    pub http_port: u16,
    pub tls_port: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_enabled: Option<bool>,
    pub usb_passthrough_port: u16,
    pub tailscale_enabled: bool,
    /// Guests come over the owner's Tailscale, not the USBridge network.
    #[serde(skip_serializing_if = "is_false")]
    pub guest_own_tailscale: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tailscale_control_url: String,
    pub nbd_mount_command: String,
    pub state_dir: PathBuf,
    pub master_key: String,
    pub sunshine_port: u16,
    pub sunshine_capture_mode: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub capture_modes: BTreeMap<String, String>,
    pub sunshine_output_name: String,
    pub clipboard_sync_enabled: bool,
    pub clipboard_max_bytes: u64,
    pub lock_gpu_clocks_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nvenc_two_pass: Option<bool>,
    /// Older than `nvidia_power_mode`, and read only without it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nvidia_max_performance: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nvidia_power_mode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub entitlement_token: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub preferred_backend: String,
    #[serde(skip_serializing_if = "is_false")]
    pub rustshine_webrtc_disabled: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub rustshine_webtransport_disabled: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub virtual_display_exclusive: bool,
    /// Not set means yes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub virtual_display_primary: Option<bool>,
    #[serde(skip_serializing_if = "is_false")]
    pub disable_awdl_during_streaming: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub streamer_channels: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub webrtc_signal_relay_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streamer_auto_update: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub streamer_update_snoozed: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_window_lock: Option<bool>,
    /// The closed-source USB part never runs without a yes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usb_broker_consent: Option<bool>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account_email: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub account_token: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub admin_pin_hash: String,
    #[serde(skip_serializing_if = "is_false")]
    pub always_require_pin: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub disable_master_key_remote: bool,
    /// Settings of another version stay in the file.
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

fn is_false(value: &bool) -> bool {
    !value
}

impl Default for Config {
    fn default() -> Self {
        Self {
            app_name: "USBridge Agent".into(),
            listen_host: "0.0.0.0".into(),
            http_port: 8080,
            tls_port: 8443,
            tls_enabled: None,
            usb_passthrough_port: 8090,
            tailscale_enabled: true,
            guest_own_tailscale: false,
            tailscale_control_url: String::new(),
            nbd_mount_command: String::new(),
            state_dir: state_dir(),
            master_key: String::new(),
            sunshine_port: 47990,
            sunshine_capture_mode: String::new(),
            capture_modes: BTreeMap::new(),
            sunshine_output_name: String::new(),
            clipboard_sync_enabled: true,
            clipboard_max_bytes: 200 << 20,
            lock_gpu_clocks_enabled: false,
            nvenc_two_pass: None,
            nvidia_max_performance: None,
            nvidia_power_mode: String::new(),
            entitlement_token: String::new(),
            preferred_backend: String::new(),
            rustshine_webrtc_disabled: false,
            rustshine_webtransport_disabled: false,
            virtual_display_exclusive: false,
            virtual_display_primary: None,
            disable_awdl_during_streaming: false,
            streamer_channels: BTreeMap::new(),
            webrtc_signal_relay_enabled: None,
            streamer_auto_update: None,
            streamer_update_snoozed: String::new(),
            remote_window_lock: None,
            usb_broker_consent: None,
            account_email: String::new(),
            account_token: String::new(),
            admin_pin_hash: String::new(),
            always_require_pin: false,
            disable_master_key_remote: false,
            other: BTreeMap::new(),
        }
    }
}

static APART: OnceLock<PathBuf> = OnceLock::new();

/// This agent works beside the one of this computer: with a folder and ports
/// of its own, and without touching what belongs to the other. To be said
/// before anything else.
pub fn stay_apart(folder: PathBuf) {
    let _ = APART.set(folder);
}

pub fn apart() -> Option<&'static Path> {
    APART.get().map(PathBuf::as_path)
}

fn state_dir() -> PathBuf {
    if let Some(folder) = apart() {
        return folder.to_owned();
    }
    dirs::config_dir().map_or_else(|| PathBuf::from("var"), |base| base.join("usbridge-agent"))
}

/// Where the settings are, unless told otherwise.
pub fn default_path() -> PathBuf {
    state_dir().join("config.yaml")
}

impl Config {
    /// A file that is not there yet has the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let mut config: Self = match fs::read_to_string(path) {
            // An empty file is nothing, not a map.
            Ok(text) if text.trim().is_empty() => Self::default(),
            Ok(text) => serde_yaml_ng::from_str(&text)?,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        if config.state_dir.as_os_str().is_empty() || config.state_dir == Path::new("./var") {
            config.state_dir = state_dir();
        } else if config.state_dir.is_relative() {
            config.state_dir = path.parent().unwrap_or(Path::new(".")).join(&config.state_dir);
        }
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        Ok(files::replace(path, serde_yaml_ng::to_string(self)?.as_bytes())?)
    }

    pub fn https(&self) -> bool {
        self.tls_enabled.unwrap_or(true)
    }
    pub fn two_pass(&self) -> bool {
        self.nvenc_two_pass.unwrap_or(false)
    }
    pub fn auto_update(&self) -> bool {
        self.streamer_auto_update.unwrap_or(true)
    }
    pub fn window_lock(&self) -> bool {
        self.remote_window_lock.unwrap_or(false)
    }
    pub fn signal_relay(&self) -> bool {
        self.webrtc_signal_relay_enabled.unwrap_or(true)
    }
    pub fn test_channel(&self, streamer: &str) -> bool {
        self.streamer_channels.get(streamer).is_some_and(|c| c == "test")
    }

    pub fn power_mode(&self) -> &str {
        match self.nvidia_power_mode.as_str() {
            mode if POWER_MODES.contains(&mode) => mode,
            _ if self.nvidia_max_performance == Some(false) => "driver",
            _ => "max",
        }
    }

    /// Where clients come to.
    pub fn address(&self) -> (String, u16) {
        (self.listen_host().to_owned(), self.http_port)
    }

    /// The same by HTTPS, if that is on.
    pub fn secure_address(&self) -> Option<(String, u16)> {
        self.https().then(|| (self.listen_host().to_owned(), self.tls_port))
    }

    /// Empty means this computer only.
    pub fn listen_host(&self) -> &str {
        match self.listen_host.trim() {
            "" => "127.0.0.1",
            host => host,
        }
    }

    /// The part the agent's window is shown.
    pub fn for_window(&self) -> usbridge_agent_admin::types::Config {
        usbridge_agent_admin::types::Config {
            listen_host: self.listen_host.clone(),
            http_port: self.http_port,
            tls_port: self.tls_port,
            tls_enabled: self.tls_enabled,
            tailscale_control_url: self.tailscale_control_url.clone(),
            master_key: self.master_key.clone(),
            sunshine_port: self.sunshine_port,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_empty_file_has_the_defaults() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.yaml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());
        fs::write(&path, "\n").unwrap();
        assert_eq!(Config::load(&path).unwrap(), Config::default());
        fs::write(&path, "http_port: [").unwrap();
        assert!(matches!(Config::load(&path), Err(ConfigError::Format(_))));
    }

    /// As the Go agent writes it.
    #[test]
    fn a_go_file_comes_back_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config.yaml");
        fs::write(&path, "app_name: Test Agent\nhttp_port: 9000\nstate_dir: data/state\nmaster_key: abc\nclipboard_sync_enabled: false\ntls_enabled: false\ncapture_modes:\n    vibepollo: kwin\nfrom_the_future:\n    - 1\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!((config.http_port, config.usb_passthrough_port, config.https()), (9000, 8090, false));
        assert_eq!(config.state_dir, folder.path().join("data/state"));
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("from_the_future"), "{text}");
        assert!(!text.contains("streamer_auto_update"), "a default is not written down: {text}");
    }

    #[test]
    fn the_older_power_switch_counts_only_alone() {
        let mut config = Config { nvidia_max_performance: Some(false), ..Default::default() };
        assert_eq!(config.power_mode(), "driver");
        config.nvidia_power_mode = "adaptive".into();
        assert_eq!(config.power_mode(), "adaptive");
        assert_eq!(Config::default().power_mode(), "max");
    }
}
