//! Disk images, and when snapshots are taken.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::api::types::SnapshotTiming;

use super::{agent, page::show_images, work::{failed, work}};
use crate::{
    app::{App, lock},
    host::view::{self},
    session::images,
    ui::{AppWindow, Host},
};

pub(super) fn switch_image(app: &Arc<App>, window: &AppWindow, name: &str, mode: usize, on: bool) {
    let (this, name) = (app.clone(), name.to_owned());
    work(app, window, if on { "Connected a disk image" } else { "Disconnected a disk image" }, move |agent| async move {
        if on { images::connect(&this, &agent, &name, view::DRIVE_MODES[mode.min(1)]).await } else { images::disconnect(&this, &agent, &name).await }
    });
}

pub(super) fn save_timing(app: &Arc<App>, window: &AppWindow) {
    let timing = {
        let host = lock(&app.host);
        let now = &host.facts.card.snapshots;
        let number = |id: &str, name: &str, now: u32| match host.typed(id) {
            None => Ok(now),
            Some(text) => text.trim().parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("{name}: enter a number above zero.")),
        };
        number("quiet", "Idle delay", now.quiet_period_sec).and_then(|quiet| {
            let minutes: u32 = number("interval", "Max interval", now.max_snapshot_interval_sec / 60)?;
            Ok(SnapshotTiming { quiet_period_sec: quiet, max_snapshot_interval_sec: minutes.saturating_mul(60), ..now.clone() })
        })
    };
    match timing {
        Ok(timing) => work(app, window, "Changed when snapshots are taken", |agent| async move { agent.set_snapshot_timing(&timing).await.map_err(failed) }),
        Err(problem) => window.global::<Host>().set_problem(problem.into()),
    }
}

/// An entry of the menu of an image of this computer.
pub(super) fn pick_image(app: &Arc<App>, window: &AppWindow, name: &str, index: usize) {
    let Some(agent) = agent(app) else { return };
    if index == 0 { images::copy(app, agent, name) } else { images::forget(app, name) }
    show_images(app, window);
}
