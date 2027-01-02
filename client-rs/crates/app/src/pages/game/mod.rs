//! Game Mode: which controls lie over the picture, and their editor.

mod state;
mod drawing;
mod library;
mod item;
mod editor;
mod fingers;

use std::sync::Arc;

use slint::ComponentHandle;

use crate::{app::{App, lock}, pages::{on, phase_of}, platform, ui::{AppWindow, Game as Page}};
use editor::bind_editor;
use fingers::mark;
use library::{choose, paste, switch};
use state::{set, show};

pub use fingers::touched;
pub(super) use drawing::covers;
pub(super) use library::{leave, meet};
pub(crate) use library::open_menu;
pub use state::{Game, is_on, no_controls, wanted_layer};

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    bind_menu(app, window);
    bind_editor(app, window);
}

fn bind_menu(app: &Arc<App>, window: &AppWindow) {
    window.global::<Page>().set_layer(platform::GAME_LAYER);
    window.global::<Page>().set_handheld(platform::HANDHELD);
    let me = app.me();
    platform::on_controls_touched(move |finger, phase, at| {
        let Some(app) = me.upgrade() else { return Vec::new() };
        if !lock(&app.game).on {
            app.touchpad.touch(finger, phase, at);
            return Vec::new();
        }
        app.controls.touch(finger, phase, at);
        app.controls.marks()
    });
    show(app, window);
    on!(app, window, Page, on_arrange, |app, w, visible, x, y, width, height| {
        let area = visible.then_some([x, y, width, height]);
        if std::mem::replace(&mut lock(&app.game).area, area) != area {
            show(app, w);
        }
    });
    on!(app, window, Page, on_touch, |app, w, phase, x, y| {
        app.controls.touch(0, phase_of(phase), (x, y));
        mark(app, w);
    });
    on!(app, window, Page, on_switch, |app, w, on| switch(app, w, on));
    on!(app, window, Page, on_fold, |app, w, on| set(app, w, |game| game.folded = on));
    on!(app, window, Page, on_choose, |app, w, id| choose(app, w, &id));
    on!(app, window, Page, on_copy_code, |app, _w| {
        let code = lock(&app.game).layout().code();
        crate::pages::copy(app, code, "The code of the layout was copied.");
    });
    on!(app, window, Page, on_paste_code, |app, w| paste(app, w));
    on!(app, window, Page, on_delete, |app, w| set(app, w, |game| {
        let id = game.layout().id;
        game.library.delete(&id);
    }));
}
