use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;

use usbridge_agent_host::autostart::State;

use super::{on, tell};
use crate::{app::{App, sentence}, show::list, ui::{AgentWindow, Preferences}};

pub fn check(app: &Arc<App>, window: &AgentWindow) {
    window.global::<Preferences>().set_update("Checking…".into());
    let app = app.clone();
    app.clone().spawn(async move {
        let result = app.admin.check_update().await;
        app.on_ui(|_, window| {
            let page = window.global::<Preferences>();
            let (found, note) = match result {
                Ok(Some(version)) => (version, "The agent restarts by itself after installing it.".into()),
                Ok(None) => (String::new(), "This is the newest version.".into()),
                Err(error) => (String::new(), sentence(&error.to_string())),
            };
            page.set_found(found.into());
            page.set_update(note.into());
        });
    });
}

fn show_autostart(app: &Arc<App>, state: State) {
    let place = app.autostart.place();
    app.on_ui(move |app, window| {
        let page = window.global::<Preferences>();
        let note = match state {
            State::Off => "Now it works only while this window or its icon is open.",
            State::On => "It is there before anybody logs in.",
            State::Later => "It works from the next start of the computer on.",
        };
        page.set_autostart(state != State::Off);
        page.set_autostart_busy(false);
        page.set_autostart_note(note.into());
        page.set_autostart_place(place.into());
        if let Some(tray) = app.tray() {
            tray.set_autostart(state != State::Off);
            tray.set_autostart_busy(false);
        }
    });
}

pub fn look_at_autostart(app: &Arc<App>) {
    let app = app.clone();
    app.clone().spawn(async move {
        let _ = tokio::task::spawn_blocking(move || show_autostart(&app, app.autostart.state())).await;
    });
}

/// The system may ask for the password first.
pub fn set_autostart(app: &Arc<App>, on: bool) {
    app.on_ui(|app, window| {
        window.global::<Preferences>().set_autostart_busy(true);
        if let Some(tray) = app.tray() {
            tray.set_autostart_busy(true);
        }
    });
    let app = app.clone();
    app.clone().spawn(async move {
        let me = app.clone();
        let done = tokio::task::spawn_blocking(move || {
            let done = me.autostart.set(on);
            let state = me.autostart.state();
            show_autostart(&me, state);
            done.map(|()| state)
        }).await;
        match done {
            // The engine the system started needs the place of this one.
            Ok(Ok(State::On)) if on && cfg!(not(windows)) => drop(app.admin.make_room().await),
            Ok(Err(error)) => app.notify(sentence(&error.to_string())),
            _ => {}
        }
    });
}

/// Follows an installation the engine works on, until it ends or the engine
/// goes away to start anew.
async fn follow(app: Arc<App>) {
    loop {
        let status = app.admin.update_status().await;
        let Ok(status) = status else { break };
        let done = !status.active;
        app.on_ui(move |_, window| {
            let page = window.global::<Preferences>();
            page.set_updating(status.active || status.applying);
            page.set_progress(if status.total == 0 { 0.0 } else { 100.0 * status.done as f32 / status.total as f32 });
            page.set_update(if !status.error.is_empty() { sentence(&status.error) } else if status.applying { "Installing. The agent restarts now.".into() } else { format!("Downloading {}…", status.version) }.into());
        });
        if done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    tell!(app, window, Preferences, on_set_window_lock, |admin, on| admin.lock_window(on));
    on!(app, window, Preferences, on_set_autostart, |app, _w, on| set_autostart(app, on));
    tell!(app, window, Preferences, on_set_channel, |admin, index| admin.set_test_channel(index == 1));
    on!(app, window, Preferences, on_check, |app, w| check(app, w));
    on!(app, window, Preferences, on_install, |app, _w| {
        let me = app.clone();
        app.run(async move {
            me.admin.install_update().await?;
            follow(me).await;
            Ok(())
        });
    });
    on!(app, window, Preferences, on_list_releases, |app, _w| {
        let me = app.clone();
        app.run(async move {
            let releases = me.admin.releases().await?;
            me.on_ui(move |_, window| window.global::<Preferences>().set_releases(list(releases.into_iter().map(|r| r.tag.into()))));
            Ok(())
        });
    });
    on!(app, window, Preferences, on_install_release, |app, w| {
        let page = w.global::<Preferences>();
        let Some(tag) = slint::Model::row_data(&page.get_releases(), page.get_release() as usize) else { return };
        let me = app.clone();
        app.offer(w, format!("Install {tag}?"), "The agent restarts, and a running session ends.", "Install", async move {
            me.admin.install_release(&tag).await?;
            let app = me.clone();
            me.spawn(follow(app));
            Ok(())
        });
    });
}
