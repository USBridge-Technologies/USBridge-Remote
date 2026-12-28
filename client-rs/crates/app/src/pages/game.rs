//! Game Mode: which controls lie over the picture, and their editor.

use std::{collections::BTreeSet, sync::Arc};

use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, SharedString};
use usbridge_core::{connection::SavedConnection, game::{Control, FILE, FreeMode, Kind, Layout, Library, MOST_KEYS, Mode, PAD_BUTTONS, Phase, Shape, keys}};
use usbridge_stream::next_frame;

use super::on;
use crate::{
    app::{App, lock},
    model, platform,
    session::controls::Place,
    ui::{AppWindow, Game as Page, GameAdd, GameControl, GameItem, GameKey, GameKind, GameLooks, GameRow, GameSetting, GameShape, Session, SessionMenu, SessionPhase, TouchPhase},
};

/// Sizes go in steps of 5% from here on.
const SMALLEST: f32 = 50.0;
const SIZE_STEP: f32 = 5.0;
const RATE_STEP: u32 = 20;
const SENS_STEP: f32 = 0.25;
/// Of the opacity, in percent.
const FAINTEST: f32 = 15.0;
const OPACITY_STEP: f32 = 5.0;
/// Layouts are made for a phone held sideways, this wide at least. In less
/// room controls shrink. The same as `GameLooks.roomy`.
const ROOMY: f32 = 760.0;
/// What the editor dims has to be there soon.
const BACKDROP: std::time::Duration = std::time::Duration::from_millis(400);

const DIRECTIONS: [(&str, [&str; 4]); 4] = [
    ("WASD", ["W", "A", "S", "D"]), ("Arrows", ["UP", "LEFT", "DOWN", "RIGHT"]), ("IJKL", ["I", "J", "K", "L"]), ("Num 8426", ["NUM8", "NUM4", "NUM2", "NUM6"]),
];
const AT_THE_EDGE: [&str; 5] = ["", "SHIFT", "CTRL", "ALT", "SPACE"];
const WHILE_DRAGGED: [&str; 4] = ["", "LMB", "RMB", "MMB"];
const FREE: [FreeMode; 4] = [FreeMode::Pointer, FreeMode::Camera, FreeMode::Look, FreeMode::Nothing];
const MODES: [Mode; 4] = [Mode::Hold, Mode::Tap, Mode::Toggle, Mode::Turbo];

/// A layout being changed.
struct Draft {
    layout: Layout,
    /// To go back to.
    before: Layout,
    selected: Option<usize>,
    /// The layout to change next, once it is said what becomes of this one.
    next: Option<String>,
}

impl Draft {
    fn is_changed(&self) -> bool {
        self.layout != self.before
    }
}

#[derive(Default)]
pub struct Game {
    library: Library,
    /// The machine it is for.
    machine: String,
    on: bool,
    /// Only the button of the menu is left.
    folded: bool,
    /// The game whose variants the menu shows.
    open: Option<String>,
    draft: Option<Draft>,
    /// Where the controls are, in logical pixels of the window.
    area: Option<[f32; 4]>,
    /// The fingers that came down in it.
    fingers: BTreeSet<i32>,
}

impl Game {
    pub fn new(library: Library) -> Self {
        Self { library, ..Self::default() }
    }

    fn layout(&self) -> Layout {
        self.library.active_for(&self.machine)
    }

    /// What lies over the picture now.
    fn shown(&self) -> Layout {
        let mut layout = self.layout();
        if self.folded {
            layout = layout.folded();
        }
        let shrink = self.area.map_or(1.0, |[_, _, width, _]| (width / ROOMY).clamp(0.1, 1.0));
        for control in &mut layout.controls {
            for size in [&mut control.size, &mut control.w, &mut control.h] {
                *size *= shrink;
            }
        }
        if !platform::GAME_LAYER {
            // Parts of the video window are cut out for them, which stay.
            layout.controls.iter_mut().for_each(|c| c.floating = false);
        }
        layout
    }
}

/// The parts of the window that the controls need, with their radius, in
/// logical pixels. None where a layer of the system draws them.
pub(super) fn covers(app: &App) -> Vec<([f32; 4], f32)> {
    let game = lock(&app.game);
    let Some([left, top, width, height]) = game.area.filter(|_| !platform::GAME_LAYER && game.on) else { return Vec::new() };
    game.shown().controls.iter().map(|control| {
        let ((x, y), (w, h)) = (control.middle((width, height)), control.extent());
        ([left + x - w / 2.0, top + y - h / 2.0, w, h], radius(control))
    }).collect()
}

fn radius(control: &Control) -> f32 {
    match control.shape() {
        Shape::Round | Shape::Stick | Shape::Pill => control.extent().1 / 2.0,
        Shape::Square => 10.0,
        Shape::Area => 16.0,
    }
}

fn shown_control(control: &Control) -> GameControl {
    let (width, height) = control.extent();
    GameControl {
        shape: match control.shape() {
            Shape::Round => GameShape::Round,
            Shape::Pill => GameShape::Pill,
            Shape::Square => GameShape::Square,
            Shape::Stick => GameShape::Stick,
            Shape::Area => GameShape::Area,
        },
        text: control.text().into(),
        menu: control.kind == Kind::Menu,
        strong: is_strong(control),
        x: control.x,
        y: control.y,
        width,
        height,
        radius: radius(control),
        lit: false,
        knob_x: 0.0,
        knob_y: 0.0,
    }
}

/// The one a thumb rests on.
fn is_strong(control: &Control) -> bool {
    control.kind == Kind::PadButton && control.pad == "A"
}

/// The menu's games, and the variants of the open one.
fn rows(library: &Library, active: &str, open: Option<&str>) -> Vec<GameRow> {
    let mut rows = Vec::new();
    for group in library.groups() {
        let chosen = group.variants.iter().find(|v| v.id == active);
        let first = chosen.unwrap_or(&group.variants[0]);
        let opens = group.variants.len() > 1;
        let is_open = opens && open == Some(group.name.as_str());
        rows.push(GameRow {
            id: if opens { format!("game:{}", group.name) } else { first.id.clone() }.into(),
            text: group.name.as_str().into(),
            pad: first.uses_pad(),
            selected: chosen.is_some(),
            opens,
            open: is_open,
            nested: false,
        });
        if is_open {
            rows.extend(group.variants.iter().map(|v| GameRow {
                id: v.id.as_str().into(),
                text: if v.uses_pad() { "Gamepad" } else { "Keyboard and mouse" }.into(),
                pad: v.uses_pad(),
                selected: v.id == active,
                opens: false,
                open: false,
                nested: true,
            }));
        }
    }
    rows
}

fn pad_name(pad: &str) -> String {
    match pad {
        "LT" => "Left Trigger (LT)".into(),
        "RT" => "Right Trigger (RT)".into(),
        "LB" => "Left Bumper (LB)".into(),
        "RB" => "Right Bumper (RB)".into(),
        "LS" => "Left Stick Click".into(),
        "RS" => "Right Stick Click".into(),
        "UP" => "D-pad Up".into(),
        "DOWN" => "D-pad Down".into(),
        "LEFT" => "D-pad Left".into(),
        "RIGHT" => "D-pad Right".into(),
        "BACK" => "Back / Select".into(),
        "START" => "Start / Menu".into(),
        "GUIDE" => "Guide".into(),
        other => format!("Button {other}"),
    }
}

fn names(names: impl IntoIterator<Item = impl Into<SharedString>>) -> Vec<SharedString> {
    names.into_iter().map(Into::into).collect()
}

/// What a control can stand for.
fn mappings(kind: Kind) -> Vec<SharedString> {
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

fn steps(value: f32, from: f32, step: f32) -> i32 {
    ((value - from) / step).round().max(0.0) as i32
}

/// What the editor offers for a control.
fn item(control: &Control) -> GameItem {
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

fn change(layout: &mut Layout, selected: Option<usize>, setting: GameSetting, value: i32) {
    let index = usize::try_from(value).unwrap_or(0);
    let steps = value.max(0) as f32;
    match setting {
        GameSetting::Opacity => return layout.opacity = ((FAINTEST + steps * OPACITY_STEP) / 100.0).min(1.0),
        GameSetting::Free => return layout.free.mode = FREE.get(index).copied().unwrap_or_default(),
        _ => {}
    }
    let Some(control) = selected.and_then(|i| layout.controls.get_mut(i)) else { return };
    let on = value != 0;
    match setting {
        GameSetting::Opacity | GameSetting::Free => {}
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
fn switch_key(control: &mut Control, name: &str) {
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

fn added(kind: GameAdd) -> Vec<Control> {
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

/// Changes what is set, and shows it.
fn set(app: &Arc<App>, window: &AppWindow, change: impl FnOnce(&mut Game)) {
    {
        let mut game = lock(&app.game);
        let before = game.library.clone();
        change(&mut game);
        if game.library != before {
            app.save(FILE, &game.library);
        }
    }
    show(app, window);
}

fn show(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Page>();
    let game = lock(&app.game);
    let layout = game.layout();
    global.set_on(game.on);
    global.set_folded(game.folded);
    global.set_name(layout.name.as_str().into());
    global.set_own(!layout.is_preset());
    model::update(&global.get_rows(), rows(&game.library, &layout.id, game.open.as_deref()), |m| global.set_rows(m));
    show_draft(&game, window);
    let shown = game.shown();
    let on = game.on;
    drop(game);
    let strength = shown.opacity / window.global::<GameLooks>().get_usual();
    global.set_strength(strength);
    model::update(&global.get_controls(), shown.controls.iter().map(shown_control).collect(), |m| global.set_controls(m));
    app.controls.set_layout(shown);
    if !on && let Some(media) = app.remote.media() {
        media.unplug_pad(crate::session::pads::TOUCH);
    }
    lay(app, window);
}

fn show_draft(game: &Game, window: &AppWindow) {
    let global = window.global::<Page>();
    global.set_editing(game.draft.is_some());
    let Some(draft) = &game.draft else { return };
    let layout = &draft.layout;
    model::update(&global.get_board(), layout.controls.iter().map(shown_control).collect(), |m| global.set_board(m));
    global.set_board_opacity(steps(layout.opacity * 100.0, FAINTEST, OPACITY_STEP));
    global.set_board_free(FREE.iter().position(|m| *m == layout.free.mode).unwrap_or(0) as i32);
    global.set_board_name(layout.name.as_str().into());
    global.set_asks(draft.next.is_some());
    let selected = draft.selected.and_then(|i| layout.controls.get(i));
    global.set_selected(draft.selected.map_or(-1, |i| i as i32));
    global.set_item(selected.map(item).unwrap_or_default());
    model::update(&global.get_mappings(), selected.map(|c| mappings(c.kind)).unwrap_or_default(), |m| global.set_mappings(m));
    let bind = selected.map(|c| c.bind.as_slice()).unwrap_or_default();
    let keys = if selected.is_some_and(|c| c.kind == Kind::Button) { keys::names() } else { Vec::new() };
    model::update(&global.get_keys(), keys.into_iter().map(|name| GameKey { on: bind.contains(&name), name: name.into() }).collect(), |m| global.set_keys(m));
}

/// Puts the controls where the screen said, or takes them away.
fn lay(app: &Arc<App>, window: &AppWindow) {
    let (area, layout) = {
        let game = lock(&app.game);
        (game.area.filter(|_| game.on), game.shown())
    };
    match area {
        Some([x, y, width, height]) => {
            let scale = window.window().scale_factor();
            app.controls.arrange(Place { x: x * scale, y: y * scale, scale }, (width, height));
            if platform::GAME_LAYER {
                platform::show_controls([x, y, width, height].map(|v| (v * scale).round() as i32), &layer(window, &layout));
            }
        }
        None => {
            platform::hide_controls();
            app.controls.release();
        }
    }
    super::session::arrange(app, window);
}

/// What a layer of the system has to draw.
fn layer(window: &AppWindow, layout: &Layout) -> String {
    let looks = window.global::<GameLooks>();
    let argb = |color: slint::Color| color.as_argb_encoded().cast_signed();
    let controls: Vec<_> = layout.controls.iter().map(|c| {
        let (width, height) = c.extent();
        serde_json::json!({
            "shape": c.shape(), "text": c.text(), "menu": c.kind == Kind::Menu, "strong": is_strong(c),
            "x": c.x, "y": c.y, "width": width, "height": height, "radius": radius(c),
        })
    }).collect();
    serde_json::json!({
        "strength": layout.opacity / looks.get_usual(),
        "fill": argb(looks.get_fill()), "fillStrong": argb(looks.get_fill_strong()), "fillLit": argb(looks.get_fill_lit()),
        "edge": argb(looks.get_edge()), "edgeStrong": argb(looks.get_edge_strong()), "edgeLit": argb(looks.get_edge_lit()),
        "knob": argb(looks.get_knob()), "ink": argb(looks.get_ink()),
        "controls": controls,
    }).to_string()
}

/// The button over the picture.
pub(crate) fn open_menu(_app: &Arc<App>, window: &AppWindow) {
    let session = window.global::<Session>();
    if session.get_phase() == SessionPhase::Live {
        session.set_menu(SessionMenu::GameQuick);
    }
}

/// Another machine: it has a layout of its own, and starts without.
pub(super) fn meet(app: &Arc<App>, window: &AppWindow, connection: &SavedConnection) {
    lock(&app.game).machine = connection.place().to_owned();
    leave(app, window);
}

pub(super) fn leave(app: &Arc<App>, window: &AppWindow) {
    set(app, window, |game| {
        (game.on, game.folded, game.open, game.draft, game.area) = (false, false, None, None, None);
    });
    window.global::<Page>().set_backdrop(Image::default());
}

fn switch(app: &Arc<App>, window: &AppWindow, on: bool) {
    set(app, window, |game| (game.on, game.folded) = (on, false));
    // A phone is held sideways for a game.
    if platform::HANDHELD {
        super::session::set_fullscreen(app, window, on);
    }
}

fn choose(app: &Arc<App>, window: &AppWindow, id: &str) {
    if let Some(name) = id.strip_prefix("game:") {
        return set(app, window, |game| game.open = (game.open.as_deref() != Some(name)).then(|| name.to_owned()));
    }
    set(app, window, |game| {
        let machine = game.machine.clone();
        game.library.active.insert(machine, id.to_owned());
    });
    window.global::<Session>().set_menu(SessionMenu::None);
    switch(app, window, true);
}

fn paste(app: &Arc<App>, window: &AppWindow) {
    let layout = platform::read_text().ok_or_else(|| "There is no text in the clipboard.".to_owned()).and_then(|text| Layout::from_code(&text).map_err(|e| e.to_string()));
    match layout {
        Ok(layout) => {
            let name = layout.name.clone();
            let mut id = String::new();
            set(app, window, |game| id = game.library.save(layout));
            choose(app, window, &id);
            app.notify(format!("{name} was added."));
        }
        Err(error) => app.notify(error),
    }
}

fn edit(app: &Arc<App>, window: &AppWindow) {
    if platform::HANDHELD {
        super::session::set_fullscreen(app, window, true);
    }
    begin(app, window, None);
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let Some(frame) = next_frame(BACKDROP) else { return };
        let pixels: Vec<u8> = frame.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let picture = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&pixels, frame.width as u32, frame.height as u32);
        app.on_ui(move |app, window| {
            if lock(&app.game).draft.is_some() {
                window.global::<Page>().set_backdrop(Image::from_rgb8(picture));
            }
        });
    });
}

/// Starts to change a layout, the one in use without an id.
fn begin(app: &Arc<App>, window: &AppWindow, id: Option<&str>) {
    {
        let game = lock(&app.game);
        let (all, global) = (game.library.all(), window.global::<Page>());
        let id = id.map_or_else(|| game.layout().id, Into::into);
        global.set_layout(all.iter().position(|l| l.id == id).map_or(-1, |i| i as i32));
        model::update(&global.get_layouts(), names(all.iter().map(|l| l.name.as_str())), |m| global.set_layouts(m));
    }
    set(app, window, |game| {
        let mut layout = id.and_then(|id| game.library.find(id)).unwrap_or_else(|| game.layout());
        if layout.is_preset() {
            // It is saved as a copy.
            layout.name += " *";
        }
        game.draft = Some(Draft { before: layout.clone(), layout, selected: None, next: None });
    });
}

fn named(mut layout: Layout) -> Layout {
    if layout.name.trim().is_empty() {
        layout.name = "Layout".into();
    }
    layout
}

fn finish(app: &Arc<App>, window: &AppWindow, save: bool) {
    let draft = lock(&app.game).draft.take();
    if let Some(draft) = draft.filter(|_| save) {
        set(app, window, |game| {
            let id = game.library.save(named(draft.layout));
            let machine = game.machine.clone();
            game.library.active.insert(machine, id);
        });
        switch(app, window, true);
    } else {
        let on = lock(&app.game).on;
        show(app, window);
        if platform::HANDHELD {
            super::session::set_fullscreen(app, window, on);
        }
    }
    window.global::<Page>().set_backdrop(Image::default());
}

fn redraw(app: &App, window: &AppWindow, change: impl FnOnce(&mut Draft)) {
    let mut game = lock(&app.game);
    if let Some(draft) = &mut game.draft {
        change(draft);
        show_draft(&game, window);
    }
}

/// A finger at a place in the window, in logical pixels. Returns whether it is
/// one for the game, where the UI toolkit is not to act on it as well. Where the
/// video window takes touches, only those on the controls come here.
pub fn touched(app: &Arc<App>, window: &AppWindow, finger: i32, phase: Phase, (x, y): (f32, f32)) -> bool {
    if phase == Phase::Down {
        let session = window.global::<Session>();
        // These lie above the controls, and a press beside a menu closes it.
        if session.get_menu() != SessionMenu::None || session.get_keyboard() {
            return false;
        }
        let mut game = lock(&app.game);
        let within = |[left, top, width, height]: [f32; 4]| (left..left + width).contains(&x) && (top..top + height).contains(&y);
        if platform::GAME_LAYER || !game.on || !game.area.is_some_and(within) {
            return false;
        }
        game.fingers.insert(finger);
    }
    let area = {
        let mut game = lock(&app.game);
        let ours = if matches!(phase, Phase::Up | Phase::Lost) { game.fingers.remove(&finger) } else { game.fingers.contains(&finger) };
        if !ours {
            return false;
        }
        game.area
    };
    // Without an area they were let go of when it went.
    if let Some([left, top, ..]) = area {
        app.controls.touch(finger, phase, (x - left, y - top));
        mark(app, window);
    }
    true
}

fn mark(app: &App, window: &AppWindow) {
    let global = window.global::<Page>();
    let controls = lock(&app.game).shown().controls;
    let rows = controls.iter().zip(app.controls.marks()).map(|(control, mark)| GameControl { lit: mark.lit, knob_x: mark.knob.0, knob_y: mark.knob.1, ..shown_control(control) });
    model::update(&global.get_controls(), rows.collect(), |m| global.set_controls(m));
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    window.global::<Page>().set_layer(platform::GAME_LAYER);
    window.global::<Page>().set_handheld(platform::HANDHELD);
    let controls = app.controls.clone();
    platform::on_controls_touched(move |finger, phase, at| {
        controls.touch(finger, phase, at);
        controls.marks()
    });
    show(app, window);
    on!(app, window, Page, on_arrange, |app, w, visible, x, y, width, height| {
        let area = visible.then_some([x, y, width, height]);
        if std::mem::replace(&mut lock(&app.game).area, area) != area {
            show(app, w);
        }
    });
    on!(app, window, Page, on_touch, |app, w, phase, x, y| {
        let phase = match phase {
            TouchPhase::Down => Phase::Down,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Up => Phase::Up,
            TouchPhase::Lost => Phase::Lost,
        };
        app.controls.touch(0, phase, (x, y));
        mark(app, w);
    });
    on!(app, window, Page, on_switch, |app, w, on| switch(app, w, on));
    on!(app, window, Page, on_fold, |app, w, on| set(app, w, |game| game.folded = on));
    on!(app, window, Page, on_choose, |app, w, id| choose(app, w, &id));
    on!(app, window, Page, on_copy_code, |app, _w| {
        let code = lock(&app.game).layout().code();
        super::copy(app, code, "The code of the layout was copied.");
    });
    on!(app, window, Page, on_paste_code, |app, w| paste(app, w));
    on!(app, window, Page, on_delete, |app, w| set(app, w, |game| {
        let id = game.layout().id;
        game.library.delete(&id);
    }));
    on!(app, window, Page, on_edit, |app, w| edit(app, w));
    on!(app, window, Page, on_edit_other, |app, w, index| {
        let all = lock(&app.game).library.all();
        let Some(next) = usize::try_from(index).ok().filter(|_| index != w.global::<Page>().get_layout()).and_then(|i| all.get(i)) else { return };
        // Nothing is asked where nothing would be lost.
        if lock(&app.game).draft.as_ref().is_some_and(Draft::is_changed) {
            redraw(app, w, |draft| draft.next = Some(next.id.clone()));
        } else {
            begin(app, w, Some(&next.id));
        }
    });
    on!(app, window, Page, on_go_on, |app, w, save| {
        let draft = lock(&app.game).draft.take();
        let Some(Draft { layout, next: Some(next), .. }) = draft else { return };
        if save {
            set(app, w, |game| drop(game.library.save(named(layout))));
        }
        begin(app, w, Some(&next));
    });
    on!(app, window, Page, on_stay, |app, w| redraw(app, w, |draft| draft.next = None));
    on!(app, window, Page, on_finish, |app, w, save| finish(app, w, save));
    on!(app, window, Page, on_reset, |app, w| redraw(app, w, |draft| {
        draft.layout = draft.before.clone();
        draft.selected = None;
    }));
    on!(app, window, Page, on_select, |app, w, index| redraw(app, w, |draft| draft.selected = usize::try_from(index).ok().filter(|i| *i < draft.layout.controls.len())));
    on!(app, window, Page, on_drag, |app, w, x, y| redraw(app, w, |draft| {
        if let Some(control) = draft.selected.and_then(|i| draft.layout.controls.get_mut(i)) {
            (control.x, control.y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        }
    }));
    on!(app, window, Page, on_add, |app, w, kind| redraw(app, w, |draft| {
        draft.layout.controls.extend(added(kind));
        draft.layout.mend();
        draft.selected = Some(draft.layout.controls.len() - 1);
    }));
    on!(app, window, Page, on_remove, |app, w| redraw(app, w, |draft| {
        if let Some(i) = draft.selected.filter(|i| draft.layout.controls[*i].kind != Kind::Menu) {
            draft.layout.controls.remove(i);
            draft.selected = None;
        }
    }));
    on!(app, window, Page, on_change, |app, w, setting, value| redraw(app, w, |draft| change(&mut draft.layout, draft.selected, setting, value)));
    on!(app, window, Page, on_switch_key, |app, w, name| redraw(app, w, |draft| {
        if let Some(control) = draft.selected.and_then(|i| draft.layout.controls.get_mut(i)) {
            switch_key(control, &name);
        }
    }));
    on!(app, window, Page, on_set_label, |app, w, label| redraw(app, w, |draft| {
        if let Some(control) = draft.selected.and_then(|i| draft.layout.controls.get_mut(i)) {
            control.label = label.trim().into();
        }
    }));
    on!(app, window, Page, on_rename, |app, w, name| redraw(app, w, |draft| draft.layout.name = name.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_shows_its_variants_when_it_is_open() {
        let library = Library::default();
        let closed = rows(&library, "preset-silksong-pad", None);
        assert_eq!(closed.iter().map(|r| (r.text.as_str(), r.pad, r.selected, r.opens)).collect::<Vec<_>>(), [
            ("GTA V", false, false, true), ("Hollow Knight: Silksong", true, true, true), ("Metin2", false, false, false), ("WASD", false, false, false),
        ]);
        let open = rows(&library, "preset-silksong-pad", Some("Hollow Knight: Silksong"));
        assert_eq!(open.len(), 6);
        assert!(open[2].nested && !open[2].selected && open[3].selected && open[3].id == "preset-silksong-pad");
    }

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
        assert_eq!((layout.opacity, layout.free.mode), (1.0, FreeMode::Look));

        let mut stick = added(GameAdd::Stick).remove(0);
        stick.keys = DIRECTIONS[0].1.map(Into::into).into();
        let mut layout = Layout { controls: vec![stick], ..Layout::default() };
        change(&mut layout, Some(0), GameSetting::Mapping, 1);
        change(&mut layout, Some(0), GameSetting::Outer, 1);
        assert_eq!((item(&layout.controls[0]).mapping, layout.controls[0].outer.as_str()), (1, "SHIFT"));
        assert!(DIRECTIONS.iter().flat_map(|(_, k)| k).chain(&AT_THE_EDGE[1..]).chain(&WHILE_DRAGGED[1..]).all(|k| keys::parse(k).is_some()));
    }
}
