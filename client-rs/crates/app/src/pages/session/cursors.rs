//! Whose cursors are seen over the picture.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::settings::Cursors;

use super::{mouse::is_captured, show_switches};
use crate::{app::App, pages::{game, on}, session::media::Media, ui::{self, AppWindow, Session}};

pub fn show_choice(cursors: Cursors, window: &AppWindow) {
    window.global::<Session>().set_cursors(match cursors {
        Cursors::Local => ui::Cursors::Local,
        Cursors::Remote => ui::Cursors::Remote,
        Cursors::Both => ui::Cursors::Both,
    });
}

/// The cursors over the picture, as chosen and as the mouse is used now.
pub(super) fn show_cursors(app: &App, window: &AppWindow, media: &Media, remote_too: bool) {
    let (local, remote) = app.settings().cursors().shown(media.is_kvm(), is_captured());
    // Only a finger that is a touchpad moves one over a picture that zooms.
    let moves = !media.zooms() || (app.settings().touch_cursor && !game::is_on(app));
    media.show_local_cursor(local && moves);
    window.global::<Session>().set_pointer_hidden(!local);
    if remote_too {
        media.show_remote_cursor(remote);
    }
}

/// The mouse is used in another way now.
pub fn refresh_cursors(app: &App, window: &AppWindow) {
    if let Some(media) = app.remote.media() {
        show_cursors(app, window, &media, false);
    }
}

fn choose_cursors(app: &App, window: &AppWindow, cursors: Cursors) {
    app.change_settings(|s| s.set_cursors(cursors));
    show_switches(app, window);
    if let Some(media) = app.remote.media() {
        show_cursors(app, window, &media, true);
    }
}

pub(super) fn next_cursors(app: &Arc<App>, window: &AppWindow) {
    let Some(media) = app.remote.media() else { return };
    if is_captured() {
        return app.notify("A captured mouse has only the machine's cursor.");
    }
    let now = app.settings().cursors();
    let next = if window.global::<Session>().get_has_cursor() {
        now.next(media.is_kvm())
    } else if now == Cursors::Local {
        // A finger that is the mouse itself has none.
        Cursors::Both
    } else {
        Cursors::Local
    };
    choose_cursors(app, window, next);
    app.notify(match next {
        Cursors::Local => "This computer's cursor is shown.",
        Cursors::Remote => "The machine's cursor is shown.",
        Cursors::Both => "Both cursors are shown.",
    });
}

/// Whether a finger moves a cursor, or is the mouse at its place.
fn choose_touch_cursor(app: &App, window: &AppWindow, on: bool) {
    app.change_settings(|s| s.touch_cursor = on);
    show_switches(app, window);
    refresh_cursors(app, window);
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_choose_touch_cursor, |app, w, on| choose_touch_cursor(app, w, on));
    on!(app, window, Session, on_choose_cursors, |app, w, cursors| choose_cursors(app, w, match cursors {
        ui::Cursors::Local => Cursors::Local,
        ui::Cursors::Remote => Cursors::Remote,
        ui::Cursors::Both => Cursors::Both,
    }));
}
