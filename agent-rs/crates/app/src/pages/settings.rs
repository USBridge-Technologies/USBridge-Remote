use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;
use usbridge_agent_admin::types::NewsPoint;
use usbridge_agent_host::autostart::State;

use super::{on, tell};
use crate::{app::{App, lock, sentence}, scale, show::list, ui::{AgentWindow, Dialog, Preferences, Row}, words::{self, tr}};

pub fn check(app: &Arc<App>, window: &AgentWindow) {
    window.global::<Preferences>().set_update(tr!("Checking…").into());
    let app = app.clone();
    app.clone().spawn(async move {
        let result = app.admin.check_update().await;
        app.on_ui(|_, window| {
            let page = window.global::<Preferences>();
            let (found, note) = match result {
                Ok(Some(version)) => (version, tr!("The agent restarts by itself after installing it.").into()),
                Ok(None) => (String::new(), tr!("This is the newest version.").into()),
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
            State::Off => tr!("Now it works only while this window or its icon is open."),
            State::On => tr!("It is there before anybody logs in."),
            State::Later => tr!("It works from the next start of the computer on."),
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
            page.set_update(if !status.error.is_empty() { sentence(&status.error) } else if status.applying { tr!("Installing. The agent restarts now.").into() } else { tr!("Downloading {}…", status.version) }.into());
        });
        if done {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn show_news(app: &App, window: &AgentWindow) {
    let page = window.global::<Preferences>();
    let forms = lock(&app.forms);
    let Some(news) = forms.news.get(page.get_news_of() as usize) else { return };
    let code = words::LANGUAGES[words::language()].0;
    let point = |kind: &str, p: &NewsPoint| {
        let tag = match kind {
            "free" => tr!("Free"),
            "pro" => "Pro",
            "enterprise" => "Enterprise",
            "opensource" => tr!("Open source"),
            "beta" => "Beta",
            _ => "",
        };
        Row { title: p.title.get(code).into(), note: p.body.get(code).into(), tag: tag.into(), on: matches!(kind, "pro" | "enterprise"), ..Default::default() }
    };
    page.set_news_date(news.date.as_str().into());
    page.set_news(list(news.items.iter().flat_map(|item| item.points.iter().map(move |p| point(&item.kind, p)))));
}

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    let page = window.global::<Preferences>();
    page.set_languages(list(words::LANGUAGES.map(|(_, name)| name.into())));
    on!(app, window, Preferences, on_set_language, |app, w, index| {
        if let Err(error) = words::choose(index as usize) {
            app.notify(sentence(&error.to_string()));
        }
        w.global::<Preferences>().set_update(Default::default());
        app.show_again(w);
        look_at_autostart(app);
    });
    page.set_scales(list(scale::SCALES.map(|s| format!("{s}%").into())));
    on!(app, window, Preferences, on_set_scale, |app, w, index| {
        if let Err(error) = scale::choose(index as usize, w.window()) {
            app.notify(sentence(&error.to_string()));
        }
        w.global::<Preferences>().set_scale(scale::scale() as i32);
    });
    tell!(app, window, Preferences, on_set_window_lock, |admin, on| admin.lock_window(on));
    on!(app, window, Preferences, on_set_autostart, |app, _w, on| set_autostart(app, on));
    tell!(app, window, Preferences, on_set_channel, |admin, index| admin.set_test_channel(index == 1));
    on!(app, window, Preferences, on_show_news, |app, w| show_news(app, w));
    on!(app, window, Preferences, on_open_news, |app, _w| {
        let me = app.clone();
        app.run(async move {
            let news = me.admin.news().await?;
            me.on_ui(move |app, window| {
                let page = window.global::<Preferences>();
                page.set_news_versions(list(news.iter().map(|n| n.version.as_str().into())));
                page.set_news_of(0);
                lock(&app.forms).news = news;
                show_news(app, window);
                app.open(window, Dialog::News);
            });
            Ok(())
        });
    });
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
        app.offer(w, tr!("Install {}?", tag), tr!("The agent restarts, and a running session ends."), tr!("Install"), async move {
            me.admin.install_release(&tag).await?;
            let app = me.clone();
            me.spawn(follow(app));
            Ok(())
        });
    });
}
