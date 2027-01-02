//! What the user has set, kept in one file.

mod input;
mod toolbar;
mod video;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use self::{
    input::{Cursors, KeepAlive, KeyboardMode, Nudge},
    toolbar::{InputTool, Toolbar},
    video::{Codec, VideoPreferences, VideoRenderer},
};

pub const FILE: &str = "settings.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Release,
    Test,
}

/// How a browser gets the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// WebTransport where it works, WebRTC everywhere else.
    #[default]
    Auto,
    WebTransport,
    WebRtc,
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

/// Where the window was. The place is in pixels of the whole desktop and so
/// tells the monitor, too; the size is of its content, without the scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// One of this computer's, and its name for while it is unplugged.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Microphone {
    pub id: String,
    pub name: String,
}

/// Every field has a default, so files from older and newer builds load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    pub renderer: VideoRenderer,
    pub transport: Transport,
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
    /// Beside the machine's: without that one it is always shown.
    pub show_local_cursor: bool,
    /// A finger moves a cursor, rather than being the mouse at its place.
    pub touch_cursor: bool,
    pub audio_muted: bool,
    pub video: VideoPreferences,
    pub keep_alive: KeepAlive,
    /// An assistant's `ui.parse` is answered on this computer.
    pub local_models: bool,
    pub stats: StatsOverlay,
    pub toolbar: Toolbar,
    /// `None` for whichever the system uses.
    pub microphone: Option<Microphone>,
    /// Devices of this computer that each machine was given, by its address.
    pub uplinks: BTreeMap<String, BTreeSet<String>>,
    /// Disk images of this computer, by their paths.
    pub images: Vec<String>,
    /// `None` until the app has been open once.
    pub window: Option<WindowPlace>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "en".into(),
            renderer: VideoRenderer::Auto,
            transport: Transport::default(),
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
            show_local_cursor: true,
            touch_cursor: true,
            audio_muted: false,
            video: VideoPreferences::default(),
            keep_alive: KeepAlive::default(),
            local_models: false,
            stats: StatsOverlay::default(),
            toolbar: Toolbar::default(),
            microphone: None,
            uplinks: BTreeMap::new(),
            images: Vec::new(),
            window: None,
        }
    }
}

impl Settings {
    pub fn cursors(&self) -> Cursors {
        match (self.show_local_cursor, self.show_remote_cursor) {
            (_, false) => Cursors::Local,
            (false, true) => Cursors::Remote,
            (true, true) => Cursors::Both,
        }
    }

    pub fn set_cursors(&mut self, cursors: Cursors) {
        (self.show_local_cursor, self.show_remote_cursor) = cursors.shown(false, false);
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

    #[test]
    fn cursors_are_kept_and_a_captured_mouse_has_only_the_machine_s() {
        let mut settings = Settings::default();
        assert_eq!(settings.cursors(), Cursors::Local);
        for (cursors, shown, on_kvm) in [(Cursors::Local, (true, false), (true, true)), (Cursors::Remote, (false, true), (false, true)), (Cursors::Both, (true, true), (true, true))] {
            settings.set_cursors(cursors);
            assert_eq!(settings.cursors(), cursors);
            assert_eq!((cursors.shown(false, false), cursors.shown(true, false)), (shown, on_kvm));
            assert_eq!((cursors.shown(false, true), cursors.shown(true, true)), ((false, true), (false, true)));
            assert_ne!(cursors.shown(true, false), cursors.next(true).shown(true, false));
            assert_eq!(cursors.next(false).next(false).next(false), cursors);
        }
    }
}
