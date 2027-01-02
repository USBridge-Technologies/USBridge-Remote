//! What is done with the machine, one thing at a time.

use std::sync::Arc;

use slint::{ComponentHandle, SharedString};
use usbridge_core::{activity::{Category, Entry}, api::{AgentClient, ApiError, types::{Device, DeviceStart}}};

use super::{agent, page::{forget_typing, visit}};
use crate::{
    app::App,
    host::devices::{self, Kind},
    ui::{AppWindow, Host, Session},
};

pub(super) fn failed(error: ApiError) -> String {
    error.to_string()
}

/// Does something with the machine, and reads the page again.
pub(super) fn work<F: Future<Output = Result<(), String>> + Send + 'static>(app: &Arc<App>, window: &AppWindow, what: &str, work: impl FnOnce(AgentClient) -> F) {
    let global = window.global::<Host>();
    let Some(agent) = agent(app).filter(|_| !global.get_busy()) else { return };
    global.set_busy(true);
    global.set_problem(SharedString::default());
    let (app, what, work) = (app.clone(), what.to_owned(), work(agent));
    app.runtime.clone().spawn(async move {
        let result = work.await;
        app.on_ui(move |app, window| {
            let global = window.global::<Host>();
            global.set_busy(false);
            match result {
                Ok(()) => {
                    forget_typing(app, window);
                    app.record(Entry::user(Category::Settings, what, window.global::<Session>().get_machine().as_str()));
                }
                Err(error) => global.set_problem(error.into()),
            }
            visit(app, window, global.get_page());
        });
    });
}

/// Disconnects what `leaves` names and connects `comes`.
pub(super) fn change(app: &Arc<App>, window: &AppWindow, what: &str, leaves: impl Fn(&Device) -> bool + Send + 'static, comes: Option<DeviceStart>) {
    work(app, window, what, |agent| async move { exchange(&agent, leaves, comes).await });
}

pub async fn exchange(agent: &AgentClient, leaves: impl Fn(&Device) -> bool, comes: Option<DeviceStart>) -> Result<(), String> {
    // Fresh: another client may have changed them.
    let info = agent.device_info().await.map_err(failed)?;
    let goes = comes.is_none();
    let left = devices::apply(agent, devices::change(&info, &leaves, comes)?).await.map_err(failed)?;
    if goes && devices::connected(&left).any(leaves) {
        return Err("The machine left the device connected.".into());
    }
    Ok(())
}

/// The device that is connected for a row: there is one keyboard and one
/// shared folder, but any number of images.
pub(super) fn same(kind: Kind, name: String) -> impl Fn(&Device) -> bool + Send + 'static {
    move |device| devices::kind(device) == kind && (kind != Kind::Drive || device.name == name)
}
