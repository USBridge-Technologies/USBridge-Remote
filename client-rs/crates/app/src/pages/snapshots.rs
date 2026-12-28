//! The window of the snapshots that a KVM keeps of the backup folder.

use std::{sync::Arc, time::Duration};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use usbridge_core::activity::{Category, Entry};

use super::{host::{agent, exchange}, on};
use crate::{
    app::{App, lock},
    host::{Facts, devices::{self, Kind}, view},
    ui::{AppWindow, Dialog, HostPage, Session, Snapshots},
};

const PAUSE: Duration = Duration::from_secs(5);

/// A higher count ends the reading for a window that was closed.
pub type Visit = u64;

pub(super) fn open(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Snapshots>();
    global.set_problem(SharedString::default());
    global.set_loading(true);
    super::open_dialog(window, Dialog::Snapshots);
    look(app);
}

/// Asks the KVM now, and again while the window is open.
fn look(app: &Arc<App>) {
    let Some(agent) = agent(app) else { return };
    let visit = next(app);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        while *lock(&app.snapshots) == visit {
            // The same as for the page of the storage.
            let facts = Facts::load(&agent, HostPage::Storage).await;
            app.on_ui(move |app, window| {
                if *lock(&app.snapshots) != visit {
                    return;
                }
                let global = window.global::<Snapshots>();
                match facts {
                    Ok(facts) => {
                        if global.get_loading() {
                            global.set_problem(SharedString::default());
                        }
                        show(window, &facts);
                    }
                    Err(error) => global.set_problem(error.to_string().into()),
                }
                global.set_loading(false);
            });
            tokio::time::sleep(PAUSE).await;
        }
    });
}

fn next(app: &App) -> Visit {
    let mut visit = lock(&app.snapshots);
    *visit += 1;
    *visit
}

fn show(window: &AppWindow, facts: &Facts) {
    let global = window.global::<Snapshots>();
    let (rows, refusal) = view::snapshots(facts);
    global.set_refusal(refusal.into());
    global.set_rows(ModelRc::new(VecModel::from(rows)));
}

fn close(app: &App, window: &AppWindow) {
    next(app);
    super::shut(window, Dialog::Snapshots);
}

/// The session is over.
pub fn leave(app: &App, window: &AppWindow) {
    close(app, window);
    let global = window.global::<Snapshots>();
    global.set_rows(ModelRc::default());
    global.set_busy(SharedString::default());
}

/// It takes the place of whatever is shared now.
fn mount(app: &Arc<App>, window: &AppWindow, name: &str, on: bool) {
    let global = window.global::<Snapshots>();
    let Some(agent) = agent(app).filter(|_| global.get_busy().is_empty()) else { return };
    global.set_busy(name.into());
    global.set_problem(SharedString::default());
    let start = on.then(|| devices::mtp(name));
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let done = exchange(&agent, |d| devices::kind(d) == Kind::Mtp, start).await;
        app.on_ui(move |app, window| {
            let global = window.global::<Snapshots>();
            global.set_busy(SharedString::default());
            match done {
                Ok(()) => app.record(Entry::user(Category::Settings, if on { "Mounted a snapshot" } else { "Unmounted a snapshot" }, window.global::<Session>().get_machine().as_str())),
                Err(error) => global.set_problem(error.into()),
            }
            if super::is_open(window, Dialog::Snapshots) {
                look(app);
            }
        });
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Snapshots, on_open, |app, w| open(app, w));
    on!(app, window, Snapshots, on_close, |app, w| close(app, w));
    on!(app, window, Snapshots, on_mount, |app, w, name, on| mount(app, w, &name, on));
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::{Device, DeviceInfo, Snapshot};

    use super::*;
    use crate::ui::SnapshotRow;

    #[test]
    fn the_mounted_one_is_known_by_the_connected_device() {
        let snapshot = |name: &str| Snapshot { name: name.into(), date: format!("{name} date"), size: 5 << 20, files_count: 1, is_latest: name == "b", ..Default::default() };
        let mut facts = Facts { snapshots: vec![snapshot("a"), snapshot("b")], ..Default::default() };
        facts.devices = DeviceInfo { agent_os: "USBridge".into(), devices: vec![Device { kind: "mtp".into(), name: "a".into(), status: "connected".into(), ..Default::default() }], ..Default::default() };
        let (rows, _) = view::snapshots(&facts);
        assert_eq!(rows.iter().map(|r| (r.mounted, r.latest)).collect::<Vec<_>>(), [(true, false), (false, true)]);
        let SnapshotRow { date, size, files, .. } = &rows[0];
        assert_eq!([date, size, files].map(|t| t.as_str()), ["a date", "5.0 MB", "1 file"]);
    }
}
