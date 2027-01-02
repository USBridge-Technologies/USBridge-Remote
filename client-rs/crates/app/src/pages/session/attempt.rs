//! Looking for a machine, until it is found or not.

use std::sync::Arc;

use slint::{ComponentHandle, ModelRc, SharedString};
use usbridge_core::{api::ApiError, connection::{Route, SavedConnection}};

use super::{show_switches, start::offer};
use crate::{app::{App, lock}, pages::{game, machines, on}, session::{self, ConnectError, clipboard, uplink}, ui::{AppWindow, Session}};

pub fn open(app: &Arc<App>, window: &AppWindow, connection: SavedConnection) {
    let global = window.global::<Session>();
    global.set_attempt(connection.name.as_str().into());
    global.set_attempt_error(SharedString::default());
    *lock(&app.opened) = Some(connection.clone());
    session::open(app, connection.clone(), |app, generation, result| {
        app.on_ui(move |app, window| {
            if !app.remote.is_current(generation) {
                return;
            }
            match result {
                Ok(target) => {
                    enter(app, window, &connection);
                    if target.is_distant() {
                        window.global::<Session>().set_route("Internet".into());
                    }
                    offer(app, window, &target, generation);
                    if let Some(agent) = target.agent.clone().filter(|_| !target.is_distant()) {
                        machines::enroll(app, agent, connection);
                    }
                }
                Err(error) => {
                    tracing::warn!(target: "video", %error, "could not connect");
                    window.global::<Session>().set_attempt_error(advice(&error).into());
                }
            }
        });
    });
}

/// To a machine that somebody else has invited to.
#[cfg(target_arch = "wasm32")]
pub fn open_as_guest(app: &Arc<App>, window: &AppWindow, guest: Arc<usbridge_core::invitation::Guest>) {
    let connection = SavedConnection { name: guest.device_name(), ..Default::default() };
    *lock(&app.opened) = None;
    let (generation, target) = session::open_as_guest(app, guest);
    enter(app, window, &connection);
    offer(app, window, &target, generation);
}

/// What went wrong, and what can be done about it.
fn advice(error: &ConnectError) -> String {
    match error {
        ConnectError::Agent(ApiError::Unreachable(_)) => "The machine does not answer. Check that it is switched on and that this device is in the same network, or connect through Tailscale.".into(),
        ConnectError::Agent(ApiError::Unauthorized) => "The machine does not accept the saved token. Copy the current one from the machine and enter it with Edit.".into(),
        ConnectError::NoAddress => "This connection has no address for the chosen route. Enter one with Edit.".into(),
        _ => error.to_string(),
    }
}

/// Gives up looking for a machine, or closes the news that it was not found.
fn cancel_attempt(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Session>();
    session::close(app);
    global.set_attempt(SharedString::default());
    global.set_attempt_error(SharedString::default());
}

/// From the pages of the window to the machine that was found.
fn enter(app: &Arc<App>, window: &AppWindow, connection: &SavedConnection) {
    let global = window.global::<Session>();
    global.set_attempt(SharedString::default());
    global.set_machine(connection.name.as_str().into());
    global.set_route(match connection.effective_route() {
        _ if connection.dial_host().is_none() => "Internet",
        Route::Tailscale => "Tailscale",
        _ => "LAN",
    }.into());
    global.set_stats(SharedString::default());
    global.set_displays(ModelRc::default());
    show_switches(app, window);
    clipboard::stop(app);
    game::meet(app, window, connection);
    uplink::meet(app, connection);
    *lock(&app.draft) = None;
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_cancel_attempt, |app, w| cancel_attempt(app, w));
}
