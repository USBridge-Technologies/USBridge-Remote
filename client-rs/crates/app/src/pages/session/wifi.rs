//! The Wi-Fi of this computer, kept on its channel while it streams.

use std::sync::Arc;

use slint::ComponentHandle;

use super::{set, toolbar::show_bar};
use crate::{app::{App, lock}, pages::on, platform::wifi, ui::{AppWindow, Session, SessionPhase}};

pub(super) fn ask_wifi(app: &Arc<App>) {
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let found = wifi::look();
        app.on_ui(move |app, window| {
            let global = window.global::<Session>();
            global.set_wifi(found.present);
            show_bar(&app.settings().toolbar, window);
            global.set_wifi_driver(found.driver_quiet.is_some());
            global.set_wifi_driver_quiet(found.driver_quiet == Some(true));
            global.set_wifi_needs_grant(found.needs_grant);
        });
    });
}

/// Keeps the Wi-Fi of this computer on its channel, or lets go of it.
pub(super) fn hold_wifi(app: &Arc<App>, streams: bool) {
    hold_wifi_asking(app, streams, false);
}

/// `ask`: the user turned it on, and may be asked for a password.
fn hold_wifi_asking(app: &Arc<App>, streams: bool, ask: bool) {
    let wanted = streams && app.settings().wifi_streaming;
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        if ask && let Err(error) = wifi::allow() {
            app.notify(error);
        }
        let held = {
            let mut held = lock(&app.wifi);
            if !wanted {
                *held = None;
            } else if held.is_none() {
                *held = wifi::Quiet::start();
            }
            held.is_some()
        };
        app.on_ui(move |app, window| {
            window.global::<Session>().set_wifi_held(held);
            if ask {
                ask_wifi(app);
            }
        });
    });
}

fn toggle_wifi_driver(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Session>();
    let quiet = !global.get_wifi_driver_quiet();
    global.set_wifi_busy(true);
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        if let Err(error) = wifi::quiet_driver(quiet) {
            app.notify(error);
        }
        app.on_ui(|app, window| {
            window.global::<Session>().set_wifi_busy(false);
            ask_wifi(app);
        });
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_ask_wifi, |app, _w| ask_wifi(app));
    on!(app, window, Session, on_toggle_wifi_streaming, |app, w| {
        let global = w.global::<Session>();
        // On, but not allowed yet: a click asks again rather than turning it off.
        let grant = app.settings().wifi_streaming && global.get_wifi_needs_grant();
        if !grant {
            set(app, w, |s| s.wifi_streaming = !s.wifi_streaming);
        }
        let on = app.settings().wifi_streaming;
        hold_wifi_asking(app, global.get_phase() == SessionPhase::Live, on);
    });
    on!(app, window, Session, on_toggle_wifi_driver, |app, w| toggle_wifi_driver(app, w));
}
