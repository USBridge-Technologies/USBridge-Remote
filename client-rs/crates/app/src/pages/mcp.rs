//! The switch for AI assistants on this computer, and what helps them see.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::mcp;

use super::on;
use crate::{app::{App, lock}, session::vision::{self, Assisted}, ui::{AppWindow, Mcp, Shell}};

fn show(app: &App, window: &AppWindow) {
    let port = lock(&app.mcp).as_ref().map(|p| p.port);
    let global = window.global::<Mcp>();
    global.set_running(port.is_some());
    global.set_config(mcp::config(port.unwrap_or(mcp::PORT)).into());
    global.set_models(app.settings().local_models);
    global.set_vision(app.vision.draws());
    let (note, failed) = app.vision.note();
    global.set_models_note(note.into());
    global.set_models_failed(failed);
}

fn changed(app: &Arc<App>) {
    app.on_ui(|app, window| show(app, window));
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    show(app, window);
    on!(app, window, Mcp, on_copy, |app, w| super::copy(app, w.global::<Mcp>().get_config().into(), "Configuration copied"));
    on!(app, window, Mcp, on_set_models, |app, w, on| {
        app.change_settings(|s| s.local_models = on);
        if on { vision::prepare(app, changed) } else { vision::refresh(app, changed) }
        show(app, w);
    });
    on!(app, window, Mcp, on_set_vision, |app, w, on| {
        vision::draw(app, on);
        vision::refresh(app, changed);
        show(app, w);
    });
    on!(app, window, Mcp, on_toggle, |app, w| {
        w.global::<Shell>().set_dialog_error(Default::default());
        if lock(&app.mcp).take().is_some() {
            vision::refresh(app, changed);
            return show(app, w);
        }
        let app = app.clone();
        app.runtime.clone().spawn(async move {
            let started = mcp::start(&app.runtime, mcp::PORT, Arc::new(Assisted::new(app.me()))).await;
            app.on_ui(move |app, window| {
                match started {
                    Ok(proxy) => *lock(&app.mcp) = Some(proxy),
                    Err(error) => window.global::<Shell>().set_dialog_error(format!("Port {} of this computer cannot be used: {error}", mcp::PORT).into()),
                }
                vision::refresh(app, changed);
                show(app, window);
            });
        });
    });
}
