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
    pub show_remote_cursor: bool,
    pub audio_muted: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            renderer: VideoRenderer::Auto,
            sync_frames_to_display: true,
            swap_win_alt: false,
            update_channel: UpdateChannel::Release,
            tailscale_enabled: true,
            control_url: String::new(),
            auto_sync_new_connections: true,
            clipboard_sync: true,
            show_remote_cursor: false,
            audio_muted: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_files_fill_from_defaults() {
        let s: Settings = serde_json::from_str(r#"{"swap_win_alt":true,"from_the_future":1}"#).unwrap();
        assert_eq!(s, Settings { swap_win_alt: true, ..Settings::default() });
    }
}
