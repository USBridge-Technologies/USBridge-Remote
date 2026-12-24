//! Client preferences.

use serde::{Deserialize, Serialize};

pub const FILE: &str = "settings.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Release,
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoRenderer {
    #[default]
    Auto,
    Vulkan,
    D3d11,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    #[default]
    H265,
    Av1,
    /// Intra-only and lossless-like, for fast local networks.
    PyroWave,
}

/// What to ask a machine to stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoPreferences {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub hdr: bool,
    pub color_444: bool,
    /// 0 is off; more is smoother on an uneven network, and later.
    pub playout_buffer: u8,
    pub smooth_gaps: bool,
}

impl Default for VideoPreferences {
    fn default() -> Self {
        Self { codec: Codec::H265, width: 1920, height: 1080, fps: 60, bitrate_kbps: 20_000, hdr: false, color_444: false, playout_buffer: 0, smooth_gaps: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nudge {
    #[default]
    Mouse,
    Shift,
}

/// Does something small on the machine after a while without input, so it
/// neither sleeps nor locks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeepAlive {
    pub nudge: Nudge,
    /// 0 is off.
    pub idle_seconds: u32,
}

/// How keys pressed here reach the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyboardMode {
    /// As keys: the machine's layout decides what they write.
    #[default]
    Keys,
    /// As the characters they write here, whatever the machine's layout is.
    Characters,
    /// The same, and the machine pastes them instead of typing.
    Clipboard,
}

/// Figures drawn over the picture. Both sizes are in percent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsOverlay {
    pub shown: bool,
    pub size: u32,
    pub background: u32,
}

impl Default for StatsOverlay {
    fn default() -> Self {
        Self { shown: false, size: 60, background: 100 }
    }
}

/// What the bar of a session has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Toolbar {
    pub video: bool,
    pub display: bool,
    pub rate: bool,
    pub size: bool,
    pub sound: bool,
    pub stats: bool,
    pub stats_settings: bool,
    pub keyboard: bool,
    pub layout: bool,
    pub mouse: bool,
    pub clipboard: bool,
    pub screenshot: bool,
    pub hotkeys: bool,
    pub keep_alive: bool,
    pub benchmark: bool,
    pub wifi: bool,
    pub mcp: bool,
    pub fullscreen: bool,
    /// The button of all tools.
    pub more: bool,
    pub route: bool,
}

impl Toolbar {
    pub const EVERYTHING: Self = Self {
        video: true, display: true, rate: true, size: true, sound: true, stats: true, stats_settings: true,
        keyboard: true, layout: true, mouse: true, clipboard: true, screenshot: true,
        hotkeys: true, keep_alive: true, benchmark: true, wifi: true, mcp: true,
        fullscreen: true, more: true, route: true,
    };
    /// Without what is seldom needed.
    pub const UNIVERSAL: Self = Self { hotkeys: false, keep_alive: false, benchmark: false, ..Self::EVERYTHING };
    /// Only the way out of a small window.
    pub const MINIMAL: Self = Self {
        video: false, display: false, rate: false, size: false, sound: false, stats: false, stats_settings: false,
        keyboard: false, layout: false, mouse: false, clipboard: false, screenshot: false,
        hotkeys: false, keep_alive: false, benchmark: false, wifi: false, mcp: false,
        fullscreen: true, more: false, route: false,
    };
}

impl Default for Toolbar {
    fn default() -> Self {
        Self::UNIVERSAL
    }
}

/// Every field has a default, so files from older and newer builds load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub renderer: VideoRenderer,
    pub sync_frames_to_display: bool,
    pub swap_win_alt: bool,
    pub update_channel: UpdateChannel,
    pub tailscale_enabled: bool,
    /// A Headscale server; empty for Tailscale itself.
    pub control_url: String,
    pub auto_sync_new_connections: bool,
    pub clipboard_sync: bool,
    pub keyboard_mode: KeyboardMode,
    /// The Wi-Fi of this computer does not look for other networks while
    /// something is streamed.
    pub wifi_streaming: bool,
    pub show_remote_cursor: bool,
    pub audio_muted: bool,
    pub video: VideoPreferences,
    pub keep_alive: KeepAlive,
    /// An assistant's `ui.parse` is answered on this computer.
    pub local_models: bool,
    pub stats: StatsOverlay,
    pub toolbar: Toolbar,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            renderer: VideoRenderer::Auto,
            sync_frames_to_display: true,
            swap_win_alt: false,
            update_channel: UpdateChannel::Release,
            tailscale_enabled: false,
            control_url: String::new(),
            auto_sync_new_connections: true,
            clipboard_sync: true,
            keyboard_mode: KeyboardMode::default(),
            wifi_streaming: true,
            show_remote_cursor: false,
            audio_muted: false,
            video: VideoPreferences::default(),
            keep_alive: KeepAlive::default(),
            local_models: false,
            stats: StatsOverlay::default(),
            toolbar: Toolbar::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_files_fill_from_defaults() {
        let s: Settings = serde_json::from_str(r#"{"swap_win_alt":true,"from_the_future":1,"toolbar":{"mcp":false}}"#).unwrap();
        assert_eq!(s, Settings { swap_win_alt: true, toolbar: Toolbar { mcp: false, ..Toolbar::default() }, ..Settings::default() });
    }
}
