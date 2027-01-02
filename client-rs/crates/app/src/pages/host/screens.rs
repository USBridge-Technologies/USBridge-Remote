//! The screens of the machine.

use std::sync::Arc;

use super::{form::ask, work::{failed, work}};
use crate::{
    app::{App, lock},
    host::{forms::Act, view::{self, MonitorAct}},
    pages::{open_dialog, session},
    ui::{AppWindow, Dialog},
};

/// Streams another screen.
pub(super) fn select_monitor(app: &Arc<App>, window: &AppWindow, path: &str) {
    let path = path.to_owned();
    let to = app.clone();
    work(app, window, "Changed the streamed screen", |agent| async move {
        agent.select_monitor(&path).await.map_err(failed)?;
        to.on_ui(session::start_over);
        Ok(())
    });
}

/// An entry of a screen's menu.
pub(super) fn pick(app: &Arc<App>, window: &AppWindow, path: &str, index: usize) {
    let monitor = lock(&app.host).facts.monitors.iter().find(|m| m.path == path).cloned();
    let Some((monitor, act)) = monitor.and_then(|m| view::monitor_menu(&m).get(index).map(|(act, _)| (m, *act))) else { return };
    match act {
        MonitorAct::Remove => return ask(app, window, Act::RemoveDisplay(monitor.path)),
        MonitorAct::StreamSettings => return open_dialog(window, Dialog::VideoSettings),
        _ => {}
    }
    work(app, window, "Changed a screen", move |agent| async move {
        match act {
            MonitorAct::Enable(on) => agent.set_monitor_enabled(&monitor.monitor_id, on).await,
            MonitorAct::MakeMain => agent.set_monitor_primary(&monitor.monitor_id).await,
            MonitorAct::VirtualMain(on) => agent.set_virtual_display_primary(&monitor.path, on).await,
            MonitorAct::Remove | MonitorAct::StreamSettings => Ok(()),
        }.map_err(failed)
    });
}
