use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;

use super::{on, tell};
use crate::{app::{App, sentence}, show::list, ui::{AgentWindow, Preferences}};

fn check(app: &Arc<App>, window: &AgentWindow) {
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
