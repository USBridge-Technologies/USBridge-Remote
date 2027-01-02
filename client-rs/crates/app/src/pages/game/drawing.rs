//! Controls as the window or the system draws them.

use slint::ComponentHandle;
use usbridge_core::game::{Control, Kind, Layout, Shape};

use crate::{app::{App, lock}, platform, ui::{AppWindow, GameControl, GameLooks, GameShape}};

/// The parts of the window that the controls need, with their radius, in
/// logical pixels. None where a layer of the system draws them.
pub(in crate::pages) fn covers(app: &App) -> Vec<([f32; 4], f32)> {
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

pub(super) fn shown_control(control: &Control) -> GameControl {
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

/// What a layer of the system has to draw.
pub(super) fn layer(window: &AppWindow, layout: &Layout) -> String {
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
