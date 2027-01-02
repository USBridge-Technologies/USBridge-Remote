//! How to stream from the machine that was found, and the start of it.

use std::sync::{Arc, atomic::Ordering};

use slint::ComponentHandle;
use usbridge_core::{api::Capability, gamestream};

use super::{attempt::open, lifecycle::{disconnect, report}, mouse::release_mouse, names, quality::{draft, show_choices}, show};
use crate::{
    app::{App, lock},
    pages::{benchmark, close_dialog, host, on, open_dialog},
    platform::window_handle,
    session::{self, Screen, Target, VirtualScreen, choices},
    ui::{AppWindow, Dialog, Session, SessionPhase},
};

/// Asks how to stream, where there is a choice.
pub(super) fn offer(app: &Arc<App>, window: &AppWindow, target: &Arc<Target>, generation: u64) {
    host::meet(app, window);
    let global = window.global::<Session>();
    let can = |capability| target.agent.as_ref().is_some_and(|a| a.can(capability));
    global.set_shares_clipboard(target.agent.is_some());
    global.set_can_virtual(target.info.as_ref().is_some_and(|i| i.virtual_display_supported) && can(Capability::Display));
    global.set_can_be_main(can(Capability::DisplayMain));
    global.set_can_be_only(can(Capability::DisplayExclusive));
    show_choices(app, window);
    global.set_refresh(choices::nearest(&choices::REFRESH_RATES, choices::REFRESH) as i32);
    // A benchmark has to end first; the window waits for that.
    if (target.kvm || target.is_distant()) && !benchmark::is_running(app) {
        app.remote.app.store(0, Ordering::Relaxed);
        return stream(app, window, Screen::Physical);
    }
    show(window, SessionPhase::Ready, "");
    open_dialog(window, Dialog::StartStream);
    show_apps(app, window, Vec::new());
    let (app, target) = (app.clone(), target.clone());
    app.runtime.clone().spawn(async move {
        let apps = session::apps(&app, &target).await;
        app.on_ui(move |app, window| {
            if !apps.is_empty() && app.remote.is_current(generation) {
                show_apps(app, window, apps);
            }
        });
    });
}

/// Selects the app chosen last, on any machine, while there is one.
fn show_apps(app: &App, window: &AppWindow, mut apps: Vec<gamestream::App>) {
    if apps.is_empty() {
        apps.push(gamestream::App { id: 0, title: "Desktop".into(), hdr: false });
    }
    let last = lock(&app.last_app).clone();
    let last = apps.iter().find(|a| Some(&a.title) == last.as_ref()).map(|a| a.id);
    let chosen = gamestream::pick(&apps, last).map_or(0, |a| a.id);
    let global = window.global::<Session>();
    global.set_apps(names(&apps, |a| a.title.clone()).as_slice().into());
    global.set_app(apps.iter().position(|a| a.id == chosen).unwrap_or(0) as i32);
    *lock(&app.apps) = apps;
}

/// The one to start, and to select the next time.
fn chosen_app(app: &App, window: &AppWindow) -> u32 {
    let index = window.global::<Session>().get_app();
    let Some(chosen) = usize::try_from(index).ok().and_then(|i| lock(&app.apps).get(i).cloned()) else { return 0 };
    *lock(&app.last_app) = Some(chosen.title);
    chosen.id
}

pub(super) fn stream(app: &Arc<App>, window: &AppWindow, screen: Screen) {
    if benchmark::is_running(app) {
        return app.notify("A benchmark is running. Stop it first.");
    }
    let Some(target) = app.remote.target() else { return };
    let Some(parent) = window_handle(window) else { return show(window, SessionPhase::Failed, "This window cannot show video.") };
    let video = draft(app);
    app.change_settings(|s| s.video = video);
    *lock(&app.draft) = None;
    show_choices(app, window);
    release_mouse(app, window);
    show(window, SessionPhase::Connecting, "Connecting…");
    session::stream(app, target, screen, parent, report);
}

/// The virtual screen as last chosen.
pub(super) fn virtual_screen(window: &AppWindow) -> Screen {
    let global = window.global::<Session>();
    Screen::Virtual(VirtualScreen {
        refresh: choices::REFRESH_RATES[(global.get_refresh().max(0) as usize).min(choices::REFRESH_RATES.len() - 1)],
        primary: global.get_can_be_main() && global.get_virtual_main(),
        exclusive: global.get_can_be_only() && global.get_virtual_only(),
    })
}

/// Another screen was selected: the stream has to start anew to show it.
pub fn start_over(app: &Arc<App>, window: &AppWindow) {
    if window.global::<Session>().get_phase() == SessionPhase::Live {
        stream(app, window, Screen::Current);
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_start, |app, w, made| {
        let (screen, id) = if made { (virtual_screen(w), 0) } else { (Screen::Physical, chosen_app(app, w)) };
        app.remote.app.store(id, Ordering::Relaxed);
        close_dialog(w);
        stream(app, w, screen);
    });
    on!(app, window, Session, on_retry, |app, w| {
        let opened = lock(&app.opened).clone();
        match opened {
            _ if app.remote.target().is_some() => stream(app, w, Screen::Current),
            Some(connection) => open(app, w, connection),
            None => disconnect(app, w),
        }
    });
}
