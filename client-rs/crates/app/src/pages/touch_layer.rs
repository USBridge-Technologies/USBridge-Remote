//! The layer of the system over the picture, where there is one: the game
//! controls, or nothing but a place for fingers.

use std::{cell::RefCell, sync::Arc};

use slint::ComponentHandle;

use super::{game, session};
use crate::{app::App, platform, ui::AppWindow};

/// Where it is, in physical pixels, and what it draws.
type Laid = ([i32; 4], String);

thread_local! {
    static LAID: RefCell<Option<Laid>> = RefCell::default();
}

/// Lays it where it belongs now, or takes it away.
pub fn lay(app: &Arc<App>, window: &AppWindow) {
    if !platform::GAME_LAYER {
        return;
    }
    let scale = window.window().scale_factor();
    let room = || session::touch_room(app).map(|room| (room, game::no_controls(window)));
    let wanted = if game::is_on(app) { game::wanted_layer(app, window) } else { room() };
    let wanted = wanted.map(|(area, look)| (area.map(|v| (v * scale).round() as i32), look));
    if LAID.with_borrow(|laid| *laid == wanted) {
        return;
    }
    // It tells nothing more of the fingers that are on it.
    app.touchpad.release();
    match &wanted {
        Some((area, look)) => platform::show_controls(*area, look),
        None => platform::hide_controls(),
    }
    LAID.set(wanted);
}
