//! Which tools the bar has, and in what order.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::settings::{InputTool, Toolbar};

use super::set;
use crate::{app::App, pages::on, platform, ui::{self, AppWindow, BarTool, Host, Session, ToolChoice, ToolbarTools}};

const PRESETS: [Toolbar; 3] = if platform::HANDHELD { [Toolbar::MINIMAL, Toolbar::PHONE_UNIVERSAL, Toolbar::PHONE_EVERYTHING] } else { [Toolbar::MINIMAL, Toolbar::UNIVERSAL, Toolbar::EVERYTHING] };

/// The settings begin with the bar of a wide window.
fn own(toolbar: &Toolbar) -> &Toolbar {
    if platform::HANDHELD && *toolbar == Toolbar::UNIVERSAL { &Toolbar::PHONE_UNIVERSAL } else { toolbar }
}

pub fn show(toolbar: &Toolbar, window: &AppWindow) {
    let toolbar = own(toolbar);
    let global = window.global::<Session>();
    global.set_tools(tools(toolbar));
    global.set_tools_preset(PRESETS.iter().position(|p| p == toolbar).map_or(-1, |i| i as i32));
    let (mut on, mut off) = toolbar.inputs();
    on.retain(offered);
    off.retain(offered);
    let all: Vec<_> = on.iter().map(|t| (t, true)).chain(off.iter().map(|t| (t, false))).map(|(t, on)| ToolChoice { tool: shown_tool(*t), on }).collect();
    global.set_input_tools(all.as_slice().into());
    global.set_input_tools_on(on.len() as i32);
    show_bar(toolbar, window);
}

pub fn show_bar(toolbar: &Toolbar, window: &AppWindow) {
    let toolbar = own(toolbar);
    let global = window.global::<Session>();
    let (wifi, kvm) = (global.get_wifi(), window.global::<Host>().get_kvm());
    let shown = |roomy| bar(toolbar, wifi, kvm, roomy).into_iter().map(|(tool, line)| BarTool { tool: shown_tool(tool), line }).collect::<Vec<_>>().as_slice().into();
    global.set_bar(shown(true));
    global.set_narrow_bar(shown(false));
}

/// An assistant reaches no app of a phone, which has no keys to hold either. A
/// wide window has the others beside the picture's tools, and games elsewhere.
fn offered(tool: &InputTool) -> bool {
    use InputTool::{Game, Hotkeys, Mcp, Sound, Stats, StatsSettings};
    if platform::HANDHELD { !matches!(tool, Mcp | Hotkeys) } else { !matches!(tool, Game | Sound | Stats | StatsSettings) }
}

/// Changes what this device shows.
fn change(app: &Arc<App>, window: &AppWindow, change: impl FnOnce(&mut Toolbar)) {
    set(app, window, |s| {
        s.toolbar = *own(&s.toolbar);
        change(&mut s.toolbar);
    });
}

/// Where one of the tools that are shown is among all of the bar.
fn place(toolbar: &Toolbar, shown: usize) -> usize {
    toolbar.inputs().0.iter().enumerate().filter(|(_, tool)| offered(tool)).nth(shown).map_or(shown, |(place, _)| place)
}

/// The tools of the bar, each with whether a line is before it.
fn bar(toolbar: &Toolbar, wifi: bool, kvm: bool, roomy: bool) -> Vec<(InputTool, bool)> {
    use InputTool::{Benchmark, Card, Clipboard, Keyboard, Layout, Mcp, Mouse, Network, Scripts, Wifi};
    // What the user's hands do, what the KVM has, and what works by itself.
    let kind = |tool| match tool {
        Network | Card => 1,
        Scripts | Mcp => 2,
        _ => 0,
    };
    let mut before = None;
    let fits = |tool: &InputTool| !(platform::IN_BROWSER && matches!(tool, Benchmark | Mcp)) && offered(tool) && (wifi || *tool != Wifi) && (kvm || !matches!(tool, Network | Card | Scripts)) && (roomy || matches!(tool, Keyboard | Layout | Mouse | Clipboard | Mcp));
    toolbar.inputs().0.into_iter().filter(fits).map(|tool| {
        // Lines set the kinds apart.
        let line = before.replace(kind(tool)).is_some_and(|before| before != kind(tool));
        (tool, line)
    }).collect()
}

macro_rules! same_tools {
    ($($tool:ident)*) => {
        fn shown_tool(tool: InputTool) -> ui::InputTool {
            match tool { $(InputTool::$tool => ui::InputTool::$tool),* }
        }
        fn chosen_tool(tool: ui::InputTool) -> InputTool {
            match tool { $(ui::InputTool::$tool => InputTool::$tool),* }
        }
    };
}
same_tools!(Keyboard Layout Mouse Clipboard Game Screenshot Sound Stats StatsSettings Hotkeys KeepAlive Benchmark Wifi Network Card Scripts Mcp);

macro_rules! same_fields {
    ($($field:ident)*) => {
        fn tools(from: &Toolbar) -> ToolbarTools {
            ToolbarTools { $($field: from.$field),* }
        }
        fn choose_tools(from: &ToolbarTools, to: &mut Toolbar) {
            $(to.$field = from.$field;)*
        }
    };
}
same_fields!(video display rate size sound stats stats_settings fullscreen more route);

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_choose_tools, |app, w, chosen| change(app, w, |bar| choose_tools(&chosen, bar)));
    on!(app, window, Session, on_switch_tool, |app, w, tool, on| change(app, w, |bar| bar.switch(chosen_tool(tool), on)));
    on!(app, window, Session, on_move_tool, |app, w, from, to| {
        if let (Ok(from), Ok(to)) = (from.try_into(), to.try_into()) {
            change(app, w, |bar| bar.shift(place(bar, from), place(bar, to)));
        }
    });
    on!(app, window, Session, on_choose_preset, |app, w, preset| {
        if let Some(chosen) = usize::try_from(preset).ok().and_then(|i| PRESETS.get(i)) {
            change(app, w, |bar| *bar = *chosen);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_apart_has_lines_on_both_sides() {
        let lines = |bar: Vec<(InputTool, bool)>| bar.into_iter().filter(|(_, line)| *line).map(|(tool, _)| tool).collect::<Vec<_>>();
        let mut toolbar = Toolbar::UNIVERSAL;
        assert_eq!(lines(bar(&toolbar, true, true, true)), [InputTool::Network, InputTool::Scripts], "scripts are beside MCP");
        assert_eq!(lines(bar(&toolbar, true, false, true)), [InputTool::Mcp]);
        toolbar.shift(12, 1);
        assert_eq!(lines(bar(&toolbar, true, false, true)), [InputTool::Mcp, InputTool::Layout]);
        toolbar.shift(1, 0);
        assert_eq!(lines(bar(&toolbar, true, false, true)), [InputTool::Keyboard]);
        assert_eq!(bar(&toolbar, false, true, false).len(), 5);
        assert!(bar(&toolbar, false, false, true).iter().all(|(tool, _)| !matches!(tool, InputTool::Wifi | InputTool::Network | InputTool::Card | InputTool::Scripts)));
    }
}
