use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::{activity::{Category, Entry}, settings::{Settings, Transport, UpdateChannel, VideoRenderer}, updates};

use super::on;
use crate::{app::App, model, tailnet::control_url, ui::{AppWindow, Preferences}};

/// In the order the page lists them.
const RENDERERS: [VideoRenderer; 4] = [VideoRenderer::Auto, VideoRenderer::Vulkan, VideoRenderer::D3d11, VideoRenderer::Software];
const TRANSPORTS: [Transport; 3] = [Transport::Auto, Transport::WebTransport, Transport::WebRtc];
const CHANNELS: [UpdateChannel; 2] = [UpdateChannel::Release, UpdateChannel::Test];

fn position<T: PartialEq>(choices: &[T], value: &T) -> i32 {
    choices.iter().position(|c| c == value).unwrap_or(0) as i32
}

fn pick<T: Copy>(choices: &[T], index: i32) -> T {
    choices[(index.max(0) as usize).min(choices.len() - 1)]
}

pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Preferences>();
    let settings = app.settings();
    model::update(&global.get_languages(), vec!["English".into()], |m| global.set_languages(m));
    global.set_control_url(settings.control_url.as_str().into());
    global.set_control_error(Default::default());
    global.set_renderer(position(&RENDERERS, &settings.renderer));
    global.set_channel(position(&CHANNELS, &settings.update_channel));
    global.set_transport(position(&TRANSPORTS, &settings.transport));
    global.set_sync_frames(settings.sync_frames_to_display);
    global.set_swap_win_alt(settings.swap_win_alt);
}

/// Applies `change`, and logs what the setting was and is.
fn set<T: std::fmt::Debug>(app: &Arc<App>, window: &AppWindow, name: &str, read: impl Fn(&Settings) -> T, change: impl FnOnce(&mut Settings)) {
    let old = read(&app.settings());
    app.change_settings(change);
    let new = read(&app.settings());
    app.record(Entry::user(Category::Settings, format!("Changed {name}"), "This client").change(name, format!("{old:?}"), format!("{new:?}")));
    super::refresh(app, window);
}

fn set_control_url(app: &Arc<App>, window: &AppWindow, text: &str) {
    match control_url(text) {
        Ok(url) => {
            let text = url.map(|u| u.as_str().trim_end_matches('/').to_owned()).unwrap_or_default();
            window.global::<Preferences>().set_control_error(Default::default());
            if text != app.settings().control_url {
                set(app, window, "Tailscale control server", |s| s.control_url.clone(), |s| s.control_url = text);
                super::machines::restart_tailscale(app);
            }
        }
        Err(message) => window.global::<Preferences>().set_control_error(message.into()),
    }
}

fn check_updates(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Preferences>();
    global.set_checking_updates(true);
    global.set_update_status(Default::default());
    let (app, channel) = (app.clone(), app.settings().update_channel);
    app.runtime.clone().spawn(async move {
        let result = updates::check(channel, env!("CARGO_PKG_VERSION")).await;
        app.on_ui(move |app, window| {
            let global = window.global::<Preferences>();
            global.set_checking_updates(false);
            // The channel changed meanwhile: this is an answer about the other.
            if app.settings().update_channel != channel {
                return;
            }
            let (status, page) = match result {
                Ok(None) => ("Up to date".into(), String::new()),
                Ok(Some(update)) => (format!("v{} is available", update.version), update.page),
                Err(error) => {
                    tracing::warn!(target: "app", error, "could not look for updates");
                    ("Could not check".into(), String::new())
                }
            };
            global.set_update_status(status.into());
            global.set_update_page(page.into());
        });
    });
}

fn set_channel(app: &Arc<App>, window: &AppWindow, index: i32) {
    let global = window.global::<Preferences>();
    global.set_update_status(Default::default());
    global.set_update_page(Default::default());
    set(app, window, "update channel", |s| s.update_channel, |s| s.update_channel = pick(&CHANNELS, index));
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Preferences, on_save_control_url, |app, w, text| set_control_url(app, w, &text));
    on!(app, window, Preferences, on_set_renderer, |app, w, index| set(app, w, "video renderer", |s| s.renderer, |s| s.renderer = pick(&RENDERERS, index)));
    on!(app, window, Preferences, on_set_transport, |app, w, index| set(app, w, "connection of the stream", |s| s.transport, |s| s.transport = pick(&TRANSPORTS, index)));
    on!(app, window, Preferences, on_set_channel, |app, w, index| set_channel(app, w, index));
    on!(app, window, Preferences, on_check_updates, |app, w| check_updates(app, w));
    on!(app, window, Preferences, on_set_sync_frames, |app, w, on| set(app, w, "frame sync", |s| s.sync_frames_to_display, |s| s.sync_frames_to_display = on));
    on!(app, window, Preferences, on_set_swap_win_alt, |app, w, on| set(app, w, "Win and Alt swap", |s| s.swap_win_alt, |s| s.swap_win_alt = on));
}
