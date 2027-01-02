//! The screen of a connection to one machine. Each file has one thing the
//! screen does: how it is shown, and the answers to its callbacks.

mod attempt;
mod clipboard;
mod cursors;
mod displays;
mod fullscreen;
mod hotkeys;
mod keep_awake;
mod keyboard;
mod layout;
mod lifecycle;
mod mouse;
mod quality;
mod screenshot;
mod start;
mod statistics;
mod toolbar;
mod wifi;
mod window_events;

use std::sync::Arc;

use slint::{ComponentHandle, SharedString};
use usbridge_core::settings::Settings;

#[cfg(target_arch = "wasm32")]
pub use self::attempt::open_as_guest;
pub use self::{attempt::open, cursors::refresh_cursors, fullscreen::set_fullscreen, layout::{arrange, touch_room}, lifecycle::report, mouse::release_mouse, start::start_over, toolbar::show_bar};
use super::on;
use crate::{app::App, platform, ui::{AppWindow, Session, SessionMenu, SessionPhase}};

fn names<T>(values: &[T], name: impl Fn(&T) -> String) -> Vec<SharedString> {
    values.iter().map(|v| name(v).into()).collect()
}

fn at<T: PartialEq>(values: &[T], value: &T) -> i32 {
    values.iter().position(|v| v == value).unwrap_or(0) as i32
}

/// What the settings say, in the menus.
fn show_switches(app: &App, window: &AppWindow) {
    let (global, settings) = (window.global::<Session>(), app.settings());
    global.set_muted(settings.audio_muted);
    global.set_clipboard_sync(settings.clipboard_sync);
    global.set_wifi_streaming(settings.wifi_streaming);
    global.set_can_capture(!cfg!(any(target_os = "android", target_os = "ios")));
    let touch_cursor = platform::TOUCH_CURSOR && settings.touch_cursor;
    global.set_can_touch_cursor(platform::TOUCH_CURSOR);
    global.set_touch_cursor(touch_cursor);
    global.set_has_cursor(touch_cursor || global.get_can_capture());
    cursors::show_choice(settings.cursors(), window);
    keyboard::show_mode(settings.keyboard_mode, window);
    keep_awake::show(settings.keep_alive, window);
    statistics::show(&settings.stats, window);
    toolbar::show(&settings.toolbar, window);
}

/// Changes a setting of the menus and shows it.
fn set(app: &App, window: &AppWindow, change: impl FnOnce(&mut Settings)) {
    app.change_settings(change);
    show_switches(app, window);
}

pub fn show(window: &AppWindow, phase: SessionPhase, status: impl Into<SharedString>) {
    let global = window.global::<Session>();
    global.set_phase(phase);
    global.set_status(status.into());
    global.set_pin(SharedString::default());
    global.set_menu(SessionMenu::None);
}

/// A page about the machine covers the picture, or no longer does.
pub fn page_opened(app: &App, window: &AppWindow, picture: bool) {
    if !picture {
        release_mouse(app, window);
        keyboard::release_keys(app, window);
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    show_switches(app, window);
    wifi::ask_wifi(app);
    on!(app, window, Session, on_toggle_sound, |app, w| {
        app.change_settings(|s| s.audio_muted = !s.audio_muted);
        if let Some(media) = app.remote.media() {
            media.set_muted(app.settings().audio_muted);
        }
        show_switches(app, w);
    });
    attempt::bind(app, window);
    clipboard::bind(app, window);
    cursors::bind(app, window);
    displays::bind(app, window);
    fullscreen::bind(app, window);
    keep_awake::bind(app, window);
    keyboard::bind(app, window);
    layout::bind(app, window);
    lifecycle::bind(app, window);
    mouse::bind(app, window);
    quality::bind(app, window);
    screenshot::bind(app, window);
    start::bind(app, window);
    statistics::bind(app, window);
    toolbar::bind(app, window);
    wifi::bind(app, window);
    window_events::bind(app, window);
}
