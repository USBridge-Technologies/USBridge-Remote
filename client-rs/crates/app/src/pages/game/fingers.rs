//! Fingers on the controls.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::game::Phase;

use super::drawing::shown_control;
use crate::{app::{App, lock}, model, platform, ui::{AppWindow, Game as Page, GameControl, Session, SessionMenu}};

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

pub(super) fn mark(app: &App, window: &AppWindow) {
    let global = window.global::<Page>();
    let controls = lock(&app.game).shown().controls;
    let rows = controls.iter().zip(app.controls.marks()).map(|(control, mark)| GameControl { lit: mark.lit, knob_x: mark.knob.0, knob_y: mark.knob.1, ..shown_control(control) });
    model::update(&global.get_controls(), rows.collect(), |m| global.set_controls(m));
}
