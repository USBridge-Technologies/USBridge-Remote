//! The screens of the machine, in the menu of the bar.

use std::sync::Arc;

use slint::ComponentHandle;

use super::start::{start_over, stream, virtual_screen};
use crate::{app::App, pages::{benchmark, on}, session::choices, ui::{AppWindow, Display, Session, SessionMenu}};

/// The screens for the menu in the bar.
fn ask_displays(app: &Arc<App>) {
    let Some(target) = app.remote.target() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let Some(agent) = &target.agent else { return };
        let (monitors, info) = tokio::join!(agent.monitors(), agent.video_info());
        app.on_ui(move |app, window| match (monitors, info) {
            (Ok(monitors), Ok(info)) => {
                let global = window.global::<Session>();
                let video = app.settings().video;
                let offered = global.get_can_virtual().then_some((video.width, video.height, video.fps));
                let displays = choices::displays(&monitors, offered).into_iter().map(|(id, name)| Display { id: id.into(), name: name.into() });
                global.set_display(info.device.into());
                global.set_displays(displays.collect::<Vec<_>>().as_slice().into());
            }
            (Err(error), _) | (_, Err(error)) => {
                window.global::<Session>().set_menu(SessionMenu::None);
                app.notify(error.to_string());
            }
        });
    });
}

fn choose_display(app: &Arc<App>, window: &AppWindow, id: String) {
    // It would change the screen under a measurement.
    if benchmark::is_running(app) || id.is_empty() {
        return stream(app, window, virtual_screen(window));
    }
    let Some(target) = app.remote.target() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let Some(agent) = &target.agent else { return };
        match agent.select_monitor(&id).await {
            Ok(()) => app.on_ui(start_over),
            Err(error) => app.notify(error.to_string()),
        }
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_ask_displays, |app, _w| ask_displays(app));
    on!(app, window, Session, on_choose_display, |app, w, id| choose_display(app, w, id.into()));
}
