//! A gamepad of this computer, for the machine.

use std::sync::Arc;

use usbridge_core::api::types::Device;

use super::{form::ask, work::{failed, work}};
use crate::{
    app::{App, lock},
    host::{devices::{self, Kind}, forms::Act},
    session::pads,
    ui::AppWindow,
};

/// Gives the machine a gamepad of this computer, or takes it back.
pub(super) fn switch_pad(app: &Arc<App>, window: &AppWindow, id: &str, mode: usize, on: bool) {
    let all = lock(&app.host).pads.clone();
    let Some(place) = all.iter().position(|p| p.id == id) else { return };
    let start = {
        let host = lock(&app.host);
        let info = &host.facts.devices;
        let start = pads::start(&all[place], info, mode);
        let held = [Kind::Keyboard, Kind::Mouse].into_iter().any(|k| devices::find(info, k).is_some());
        if on && pads::is_alone(&start) && held {
            drop(host);
            return ask(app, window, Act::Instead(start));
        }
        start
    };
    work(app, window, if on { "Connected a gamepad" } else { "Disconnected a gamepad" }, |agent| async move {
        let info = agent.device_info().await.map_err(failed)?;
        let old = pads::matched(&all, &info)[place];
        // A KVM of its own ways has room for one.
        let single = on && pads::modes(&info).len() == pads::OWN.len();
        let leaves = |d: &Device| old.is_some_and(|old| std::ptr::eq(old, d)) || single && devices::kind(d) == Kind::Gamepad;
        let change = devices::change(&info, leaves, on.then_some(start))?;
        devices::apply(&agent, change).await.map(drop).map_err(failed)
    });
}
