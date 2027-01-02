//! Which tools the bar over the picture has, and in what order.

use serde::{Deserialize, Serialize};

/// The tools of the bar that the user puts in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputTool {
    Keyboard,
    Layout,
    Mouse,
    Clipboard,
    /// This and the next ones with a word about phones are in the order of a
    /// phone's bar only. A wide one has them in places of their own.
    Game,
    Screenshot,
    /// On phones.
    Sound,
    /// On phones.
    Stats,
    /// On phones.
    StatsSettings,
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
    pub const ALL: [Self; 17] = [
        Self::Keyboard, Self::Layout, Self::Mouse, Self::Clipboard, Self::Game, Self::Screenshot,
        Self::Sound, Self::Stats, Self::StatsSettings,
        Self::Hotkeys, Self::KeepAlive, Self::Benchmark, Self::Wifi, Self::Network, Self::Card, Self::Scripts, Self::Mcp,
    ];
}

/// Each of them once, whatever an older or a newer build has written.
fn every_tool<'de, D: serde::Deserializer<'de>>(from: D) -> Result<[InputTool; 17], D::Error> {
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
    pub game: bool,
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
    pub order: [InputTool; 17],
}

impl Toolbar {
    pub const EVERYTHING: Self = Self {
        video: true, display: true, rate: true, size: true, sound: true, stats: true, stats_settings: true,
        keyboard: true, layout: true, mouse: true, clipboard: true, game: false, screenshot: true,
        hotkeys: true, keep_alive: true, benchmark: true, wifi: true, network: true, card: true, scripts: true, mcp: true,
        fullscreen: true, more: true, route: true, order: InputTool::ALL,
    };
    /// Without what is seldom needed.
    pub const UNIVERSAL: Self = Self { hotkeys: false, keep_alive: false, benchmark: false, ..Self::EVERYTHING };
    /// Only the way out of a small window.
    pub const MINIMAL: Self = Self {
        video: false, display: false, rate: false, size: false, sound: false, stats: false, stats_settings: false,
        keyboard: false, layout: false, mouse: false, clipboard: false, game: false, screenshot: false,
        hotkeys: false, keep_alive: false, benchmark: false, wifi: false, network: false, card: false, scripts: false, mcp: false,
        fullscreen: true, more: false, route: false, order: InputTool::ALL,
    };

    /// A phone's bar with all of its tools.
    pub const PHONE_EVERYTHING: Self = Self { game: true, ..Self::EVERYTHING };
    /// What fits on a phone without scrolling.
    pub const PHONE_UNIVERSAL: Self = Self { keyboard: true, layout: true, mouse: true, clipboard: true, more: true, ..Self::MINIMAL };

    fn place(&mut self, tool: InputTool) -> &mut bool {
        match tool {
            InputTool::Keyboard => &mut self.keyboard,
            InputTool::Layout => &mut self.layout,
            InputTool::Mouse => &mut self.mouse,
            InputTool::Clipboard => &mut self.clipboard,
            InputTool::Game => &mut self.game,
            InputTool::Screenshot => &mut self.screenshot,
            InputTool::Sound => &mut self.sound,
            InputTool::Stats => &mut self.stats,
            InputTool::StatsSettings => &mut self.stats_settings,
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(bar.inputs(), (vec![Keyboard, Layout, Mouse, Clipboard, Screenshot, Sound, Stats, StatsSettings, Wifi, Network, Card, Scripts, Mcp], vec![Game, Hotkeys, KeepAlive, Benchmark]));
        bar.shift(12, 1);
        bar.switch(KeepAlive, true);
        bar.switch(Layout, false);
        assert_eq!(bar.inputs(), (vec![Keyboard, Mcp, Mouse, Clipboard, Screenshot, Sound, Stats, StatsSettings, Wifi, Network, Card, Scripts, KeepAlive], vec![Layout, Game, Hotkeys, Benchmark]));
        let before = bar;
        bar.shift(0, 13);
        assert_eq!(bar, before, "there is nothing to pass");
    }
}
