//! What the KVM has noted.

use std::sync::Arc;

use slint::ComponentHandle;

use super::agent;
use crate::{
    app::App,
    host::view::{self},
    pages::export,
    ui::{AppWindow, Host},
};

/// Saves what the KVM has noted, more of it than the page shows.
pub(super) fn export_events(app: &Arc<App>, window: &AppWindow) {
    const MOST: u32 = 1000;
    let Some(agent) = agent(app) else { return };
    let global = window.global::<Host>();
    global.set_busy(true);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let events = agent.events(MOST).await;
        app.on_ui(move |app, window| {
            window.global::<Host>().set_busy(false);
            match events {
                Ok(events) => export(app, "usbridge-kvm", "log", view::events_text(&events)),
                Err(error) => app.notify(format!("The KVM did not send its log: {error}")),
            }
        });
    });
}
