//! What the editor shows and changes of one control.

use slint::SharedString;
use usbridge_core::game::{Control, FreeMode, Kind, Layout, MOST_KEYS, Mode, PAD_BUTTONS, keys};

use super::library::pad_name;
use crate::ui::{GameAdd, GameItem, GameKind, GameSetting};

/// Sizes go in steps of 5% from here on.
const SMALLEST: f32 = 50.0;
const SIZE_STEP: f32 = 5.0;
const RATE_STEP: u32 = 20;
const SENS_STEP: f32 = 0.25;
/// Of the opacity, in percent.
pub(super) const FAINTEST: f32 = 15.0;
pub(super) const OPACITY_STEP: f32 = 5.0;
const DIRECTIONS: [(&str, [&str; 4]); 4] = [
    ("WASD", ["W", "A", "S", "D"]), ("Arrows", ["UP", "LEFT", "DOWN", "RIGHT"]), ("IJKL", ["I", "J", "K", "L"]), ("Num 8426", ["NUM8", "NUM4", "NUM2", "NUM6"]),
];
const AT_THE_EDGE: [&str; 5] = ["", "SHIFT", "CTRL", "ALT", "SPACE"];
const WHILE_DRAGGED: [&str; 4] = ["", "LMB", "RMB", "MMB"];
pub(super) const FREE: [FreeMode; 4] = [FreeMode::Pointer, FreeMode::Camera, FreeMode::Look, FreeMode::Nothing];
const MODES: [Mode; 4] = [Mode::Hold, Mode::Tap, Mode::Toggle, Mode::Turbo];

pub(super) fn names(names: impl IntoIterator<Item = impl Into<SharedString>>) -> Vec<SharedString> {
    names.into_iter().map(Into::into).collect()
}

/// What a control can stand for.
pub(super) fn mappings(kind: Kind) -> Vec<SharedString> {
    match kind {
        Kind::PadButton => names(PAD_BUTTONS.map(|(name, _)| pad_name(name))),
        Kind::PadStick => names(["Gamepad L", "Gamepad R"]),
        Kind::Joystick => names(DIRECTIONS.map(|(name, _)| name)),
        _ => Vec::new(),
    }
}

fn place_of(names: &[&str], name: &str) -> i32 {
    names.iter().position(|n| *n == name).map_or(-1, |i| i as i32)
}

pub(super) fn steps(value: f32, from: f32, step: f32) -> i32 {
    ((value - from) / step).round().max(0.0) as i32
}

/// What the editor offers for a control.
pub(super) fn item(control: &Control) -> GameItem {
    let kind = match control.kind {
        Kind::Button => GameKind::Button,
        Kind::Joystick => GameKind::Stick,
        Kind::Lookpad => GameKind::Area,
        Kind::PadStick => GameKind::PadStick,
        Kind::PadButton => GameKind::PadButton,
        Kind::Menu | Kind::Unknown => GameKind::Menu,
    };
    let mapping = match control.kind {
        Kind::PadButton => PAD_BUTTONS.iter().position(|(name, _)| *name == control.pad),
        Kind::PadStick => Some(usize::from(control.stick == "R")),
        Kind::Joystick => DIRECTIONS.iter().position(|(_, keys)| control.keys == *keys),
        _ => None,
    };
    GameItem {
        kind,
        mapping: mapping.map_or(-1, |i| i as i32),
        keys: control.bind.join(" + ").into(),
        label: control.label.as_str().into(),
        size: steps(control.percent(), SMALLEST, SIZE_STEP),
        floating: control.floating,
        mode: MODES.iter().position(|m| *m == control.mode).unwrap_or(0) as i32,
        rate: (control.rate_ms / RATE_STEP).max(1) as i32 - 1,
        lock: control.lock2tap,
        look: control.look,
        sens: steps(control.sens, SENS_STEP, SENS_STEP),
        diagonal: control.diag,
        outer: place_of(&AT_THE_EDGE, &control.outer),
        hold: place_of(&WHILE_DRAGGED, &control.hold_bind),
    }
}

pub(super) fn change(layout: &mut Layout, selected: Option<usize>, setting: GameSetting, value: i32) {
    let index = usize::try_from(value).unwrap_or(0);
    let steps = value.max(0) as f32;
    match setting {
        GameSetting::Opacity => return layout.opacity = ((FAINTEST + steps * OPACITY_STEP) / 100.0).min(1.0),
        GameSetting::Highlight => return layout.quiet = value == 0,
        GameSetting::Free => return layout.free.mode = FREE.get(index).copied().unwrap_or_default(),
        _ => {}
    }
    let Some(control) = selected.and_then(|i| layout.controls.get_mut(i)) else { return };
    let on = value != 0;
    match setting {
        GameSetting::Opacity | GameSetting::Highlight | GameSetting::Free => {}
        GameSetting::Size => control.resize(SMALLEST + steps * SIZE_STEP),
        GameSetting::Mapping => match control.kind {
            Kind::PadButton => {
                if let Some((name, _)) = PAD_BUTTONS.get(index) {
                    control.pad = (*name).into();
                    // It would say what the button was before.
                    control.label.clear();
                }
            }
            Kind::PadStick => control.stick = if index == 1 { "R" } else { "L" }.into(),
            Kind::Joystick => {
                if let Some((_, keys)) = DIRECTIONS.get(index) {
                    control.keys = keys.map(Into::into).into();
                }
            }
            _ => {}
        },
        GameSetting::Floating => control.floating = on,
        GameSetting::Mode => control.mode = MODES.get(index).copied().unwrap_or_default(),
        GameSetting::Rate => control.rate_ms = (value.max(0) as u32 + 1) * RATE_STEP,
        GameSetting::Lock => control.lock2tap = on,
        GameSetting::Look => {
            control.look = on;
            if on && control.sens <= 0.0 {
                control.sens = 1.5;
            }
        }
        GameSetting::Sens => control.sens = SENS_STEP * (steps + 1.0),
        GameSetting::Diagonal => control.diag = on,
        GameSetting::Outer => control.outer = AT_THE_EDGE.get(index).copied().unwrap_or_default().into(),
        GameSetting::Hold => control.hold_bind = WHILE_DRAGGED.get(index).copied().unwrap_or_default().into(),
    }
}

/// Adds a key to what a button presses, or takes it away. One is always left.
pub(super) fn switch_key(control: &mut Control, name: &str) {
    let bind = &mut control.bind;
    match bind.iter().position(|n| n == name) {
        Some(at) if bind.len() > 1 => drop(bind.remove(at)),
        None if bind.len() < MOST_KEYS => {
            bind.push(name.to_owned());
            // These go down first.
            bind.sort_by_key(|n| !keys::is_modifier(n));
        }
        _ => {}
    }
}

pub(super) fn added(kind: GameAdd) -> Vec<Control> {
    let one = |kind| vec![Control::new(kind)];
    match kind {
        GameAdd::Button => one(Kind::Button),
        GameAdd::Stick => one(Kind::Joystick),
        GameAdd::Area => one(Kind::Lookpad),
        GameAdd::PadButton => one(Kind::PadButton),
        GameAdd::PadStick => one(Kind::PadStick),
        GameAdd::Dpad => [("UP", 0.0, -0.09), ("LEFT", -0.045, 0.0), ("RIGHT", 0.045, 0.0), ("DOWN", 0.0, 0.09)]
            .map(|(pad, x, y)| Control { pad: pad.into(), x: 0.5 + x, y: 0.5 + y, size: 34.0, ..Control::new(Kind::PadButton) }).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_presses_up_to_three_keys() {
        let mut control = Control::new(Kind::Button);
        let mut after = |name| { switch_key(&mut control, name); control.bind.join("+") };
        assert_eq!(after("SPACE"), "SPACE", "one is always left");
        assert_eq!(after("G"), "SPACE+G");
        assert_eq!(after("CTRL"), "CTRL+SPACE+G", "modifiers go down first");
        assert_eq!(after("F5"), "CTRL+SPACE+G", "no more than three");
        assert_eq!(after("SPACE"), "CTRL+G");
    }

    #[test]
    fn the_editor_shows_what_it_set() {
        let mut layout = Layout { controls: added(GameAdd::Button), ..Layout::default() };
        layout.mend();
        let settings = [(GameSetting::Size, 17), (GameSetting::Mode, 3), (GameSetting::Rate, 6), (GameSetting::Lock, 1), (GameSetting::Look, 1), (GameSetting::Sens, 9)];
        for (setting, value) in settings {
            change(&mut layout, Some(0), setting, value);
        }
        layout.mend();
        let shown = item(&layout.controls[0]);
        assert_eq!((shown.size, shown.mode, shown.rate, shown.lock, shown.look, shown.sens), (17, 3, 6, true, true, 9));
        change(&mut layout, None, GameSetting::Opacity, 17);
        change(&mut layout, None, GameSetting::Free, 2);
        assert!(!layout.quiet);
        change(&mut layout, None, GameSetting::Highlight, 0);
        assert_eq!((layout.opacity, layout.free.mode, layout.quiet), (1.0, FreeMode::Look, true));

        let mut stick = added(GameAdd::Stick).remove(0);
        stick.keys = DIRECTIONS[0].1.map(Into::into).into();
        let mut layout = Layout { controls: vec![stick], ..Layout::default() };
        change(&mut layout, Some(0), GameSetting::Mapping, 1);
        change(&mut layout, Some(0), GameSetting::Outer, 1);
        assert_eq!((item(&layout.controls[0]).mapping, layout.controls[0].outer.as_str()), (1, "SHIFT"));
        assert!(DIRECTIONS.iter().flat_map(|(_, k)| k).chain(&AT_THE_EDGE[1..]).chain(&WHILE_DRAGGED[1..]).all(|k| keys::parse(k).is_some()));
    }
}
