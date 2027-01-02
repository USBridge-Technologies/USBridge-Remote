//! Keeps the machine awake while nobody touches it.

use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;
use usbridge_core::settings::{KeepAlive, Nudge};

use super::set;
use crate::{app::{App, lock}, pages::on, ui::{AppWindow, Session}};

/// How often it is seen to that the machine stays awake.
const WATCH: Duration = Duration::from_secs(5);
/// In seconds; the menu has these after "Off".
const IDLE: [u32; 5] = [30, 60, 120, 300, 600];

pub fn show(keep_alive: KeepAlive, window: &AppWindow) {
    let global = window.global::<Session>();
    let KeepAlive { nudge, idle_seconds } = keep_alive;
    global.set_keep_alive_shift(nudge == Nudge::Shift);
    global.set_keep_alive(IDLE.iter().position(|s| *s == idle_seconds).map_or(0, |i| i as i32 + 1));
}

pub(super) fn keep_awake(app: &Arc<App>, generation: u64) {
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        loop {
            tokio::time::sleep(WATCH).await;
            let Some(media) = app.remote.media().filter(|_| app.remote.is_current(generation)) else { return };
            if let Some(wifi) = &mut *lock(&app.wifi) {
                wifi.refresh();
            }
            let KeepAlive { nudge, idle_seconds } = app.settings().keep_alive;
            if idle_seconds > 0 && media.idle() >= Duration::from_secs(idle_seconds.into()) {
                media.nudge(nudge).await;
            }
        }
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_choose_keep_alive, |app, w, choice| {
        let chosen = usize::try_from(choice - 1).ok().and_then(|i| IDLE.get(i)).copied().unwrap_or_default();
        // The same once more turns it off.
        set(app, w, |s| s.keep_alive.idle_seconds = if s.keep_alive.idle_seconds == chosen { 0 } else { chosen });
    });
    on!(app, window, Session, on_choose_nudge, |app, w, shift| {
        set(app, w, |s| {
            s.keep_alive.nudge = if shift { Nudge::Shift } else { Nudge::Mouse };
            if s.keep_alive.idle_seconds == 0 {
                s.keep_alive.idle_seconds = IDLE[0];
            }
        });
    });
}
