//! Client preferences.

use std::collections::{BTreeMap, BTreeSet};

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

/// The tools of the bar that the user puts in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputTool {
    Keyboard,
    Layout,
    Mouse,
    Clipboard,
    Screenshot,
    Hotkeys,
    KeepAlive,
    Benchmark,
    Wifi,
    /// The network a KVM gives the machine.
    Network,
    /// The card of a KVM.
    Card,
    Scripts,
    Mcp,
}

impl InputTool {
    pub const ALL: [Self; 13] = [
        Self::Keyboard, Self::Layout, Self::Mouse, Self::Clipboard, Self::Screenshot,
        Self::Hotkeys, Self::KeepAlive, Self::Benchmark, Self::Wifi, Self::Network, Self::Card, Self::Scripts, Self::Mcp,
    ];
}

/// Each of them once, whatever an older or a newer build has written.
fn every_tool<'de, D: serde::Deserializer<'de>>(from: D) -> Result<[InputTool; 13], D::Error> {
    let named = Vec::<serde_json::Value>::deserialize(from)?.into_iter().filter_map(|v| serde_json::from_value(v).ok());
    let mut order = Vec::new();
    for tool in named {
        if !order.contains(&tool) {
            order.push(tool);
        }
    }
    // One that is new comes after its neighbour.
    for (i, tool) in InputTool::ALL.into_iter().enumerate() {
        if !order.contains(&tool) {
            let after = i.checked_sub(1).and_then(|i| order.iter().position(|t| *t == InputTool::ALL[i]));
            order.insert(after.map_or(order.len(), |at| at + 1), tool);
        }
    }
    Ok(order.try_into().unwrap_or(InputTool::ALL))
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
    pub network: bool,
    pub card: bool,
    pub scripts: bool,
    pub mcp: bool,
    pub fullscreen: bool,
    /// The button of all tools.
    pub more: bool,
    pub route: bool,
    #[serde(deserialize_with = "every_tool")]
    pub order: [InputTool; 13],
}

impl Toolbar {
    pub const EVERYTHING: Self = Self {
        video: true, display: true, rate: true, size: true, sound: true, stats: true, stats_settings: true,
        keyboard: true, layout: true, mouse: true, clipboard: true, screenshot: true,
        hotkeys: true, keep_alive: true, benchmark: true, wifi: true, network: true, card: true, scripts: true, mcp: true,
        fullscreen: true, more: true, route: true, order: InputTool::ALL,
    };
    /// Without what is seldom needed.
    pub const UNIVERSAL: Self = Self { hotkeys: false, keep_alive: false, benchmark: false, ..Self::EVERYTHING };
    /// Only the way out of a small window.
    pub const MINIMAL: Self = Self {
        video: false, display: false, rate: false, size: false, sound: false, stats: false, stats_settings: false,
        keyboard: false, layout: false, mouse: false, clipboard: false, screenshot: false,
        hotkeys: false, keep_alive: false, benchmark: false, wifi: false, network: false, card: false, scripts: false, mcp: false,
        fullscreen: true, more: false, route: false, order: InputTool::ALL,
    };

    fn place(&mut self, tool: InputTool) -> &mut bool {
        match tool {
            InputTool::Keyboard => &mut self.keyboard,
            InputTool::Layout => &mut self.layout,
            InputTool::Mouse => &mut self.mouse,
            InputTool::Clipboard => &mut self.clipboard,
            InputTool::Screenshot => &mut self.screenshot,
            InputTool::Hotkeys => &mut self.hotkeys,
            InputTool::KeepAlive => &mut self.keep_alive,
            InputTool::Benchmark => &mut self.benchmark,
            InputTool::Wifi => &mut self.wifi,
            InputTool::Network => &mut self.network,
            InputTool::Card => &mut self.card,
            InputTool::Scripts => &mut self.scripts,
            InputTool::Mcp => &mut self.mcp,
        }
    }

    /// The tools that can be put in order, first the ones the bar has.
    pub fn inputs(mut self) -> (Vec<InputTool>, Vec<InputTool>) {
        self.order.into_iter().partition(|tool| *self.place(*tool))
    }

    fn arrange(&mut self, on: Vec<InputTool>, off: Vec<InputTool>) {
        if let Ok(order) = [on, off].concat().try_into() {
            self.order = order;
        }
    }

    /// One switched on comes after the others.
    pub fn switch(&mut self, tool: InputTool, on: bool) {
        *self.place(tool) = on;
        let (mut shown, hidden) = self.inputs();
        if on {
            shown.retain(|t| *t != tool);
            shown.push(tool);
        }
        self.arrange(shown, hidden);
    }

    /// Among the ones the bar has.
    pub fn shift(&mut self, from: usize, to: usize) {
        let (mut shown, hidden) = self.inputs();
        if from < shown.len() && to < shown.len() {
            let tool = shown.remove(from);
            shown.insert(to, tool);
            self.arrange(shown, hidden);
        }
    }
}

impl Default for Toolbar {
    fn default() -> Self {
        Self::UNIVERSAL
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

/// Whose mouse cursors are seen over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursors {
    Local,
    Remote,
    Both,
}

impl Cursors {
    /// Whether this computer's is shown, and whether the machine's is. A
    /// captured mouse has no place here, so only the machine's can tell where
    /// it is. A KVM's picture always has one.
    pub fn shown(self, kvm: bool, captured: bool) -> (bool, bool) {
        if captured { (false, true) } else { (self != Self::Remote, kvm || self != Self::Local) }
    }

    /// The one after it, of those that look different.
    pub fn next(self, kvm: bool) -> Self {
        match self {
            Self::Local if kvm => Self::Remote,
            Self::Local => Self::Both,
            Self::Both => Self::Remote,
            Self::Remote if kvm => Self::Both,
            Self::Remote => Self::Local,
        }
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
    /// Beside the machine's: without that one it is always shown.
    pub show_local_cursor: bool,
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

    #[test]
    fn partial_files_fill_from_defaults() {
        let s: Settings = serde_json::from_str(r#"{"swap_win_alt":true,"from_the_future":1,"toolbar":{"mcp":false}}"#).unwrap();
        assert_eq!(s, Settings { swap_win_alt: true, toolbar: Toolbar { mcp: false, ..Toolbar::default() }, ..Settings::default() });
    }

    #[test]
    fn tools_keep_an_order_across_builds() {
        let read = |order: &str| serde_json::from_str::<Toolbar>(&format!(r#"{{"order":{order}}}"#)).unwrap().order;
        let order = read(r#"["mcp","from_the_future","mcp","mouse"]"#);
        assert_eq!(order[..3], [InputTool::Mcp, InputTool::Mouse, InputTool::Clipboard]);
        // As a build without scripts wrote it.
        let old = r#"["keyboard","layout","mouse","clipboard","screenshot","hotkeys","keep_alive","benchmark","wifi","mcp"]"#;
        assert_eq!(read(old), InputTool::ALL);
        assert_eq!(read("[]"), InputTool::ALL);
    }

    #[test]
    fn the_bar_s_tools_come_first_and_move_among_themselves() {
        use InputTool::*;
        let mut bar = Toolbar::UNIVERSAL;
        assert_eq!(bar.inputs(), (vec![Keyboard, Layout, Mouse, Clipboard, Screenshot, Wifi, Network, Card, Scripts, Mcp], vec![Hotkeys, KeepAlive, Benchmark]));
        bar.shift(9, 1);
        bar.switch(KeepAlive, true);
        bar.switch(Layout, false);
        assert_eq!(bar.inputs(), (vec![Keyboard, Mcp, Mouse, Clipboard, Screenshot, Wifi, Network, Card, Scripts, KeepAlive], vec![Layout, Hotkeys, Benchmark]));
        let before = bar;
        bar.shift(0, 10);
        assert_eq!(bar, before, "there is nothing to pass");
    }
}
