//! What happens to a stream from its first step to its end.

use std::sync::Arc;

use slint::{ComponentHandle, SharedString};
use usbridge_core::{activity::{Category, Entry}, gamestream::Step};

use super::{cursors::show_cursors, fullscreen::{is_fullscreen, set_fullscreen}, keep_awake::keep_awake, keyboard::{apply_keyboard_mode, show_held}, layout, mouse::release_mouse, show, statistics::measure, wifi::hold_wifi};
use crate::{
    app::App,
    pages::{benchmark, close_dialog, game, host, on, touch_layer},
    platform,
    session::{self, News, clipboard, pads, uplink, usb},
    ui::{AppWindow, Session, SessionMenu, SessionPhase},
};

/// Comes from any thread.
pub fn report(app: &Arc<App>, generation: u64, news: News) {
    app.on_ui(move |app, window| {
        if app.remote.is_current(generation) {
            tell(app, window, generation, news);
        }
    });
}

fn tell(app: &Arc<App>, window: &AppWindow, generation: u64, news: News) {
    match news {
        News::Step(Step::Contacting) => show(window, SessionPhase::Connecting, "Contacting the streamer…"),
        News::Step(Step::Pairing) => show(window, SessionPhase::Connecting, "Pairing…"),
        News::Step(Step::Launching) => show(window, SessionPhase::Connecting, "Starting the stream…"),
        News::Step(Step::EnterPin(pin)) => {
            show(window, SessionPhase::Connecting, "Waiting for the machine to accept this client.");
            window.global::<Session>().set_pin(pin.into());
        }
        News::Waiting => show(window, SessionPhase::Connecting, "Waiting for the person at the computer to let you in…"),
        News::Live => {
            show(window, SessionPhase::Live, "");
            // One entry is enough for all streams of a benchmark.
            if !benchmark::is_running(app) {
                app.record(Entry::user(Category::Connection, "Connected", window.global::<Session>().get_machine().as_str()));
            }
            set_fullscreen(app, window, is_fullscreen(window));
            if let Some(media) = app.remote.media() {
                window.global::<Session>().set_pointer_here(!media.takes_pointer());
                // A streamer without an agent keeps its own until asked.
                let told = app.remote.target().is_some_and(|t| t.agent.is_some());
                show_cursors(app, window, &media, told);
            }
            measure(app, generation);
            keep_awake(app, generation);
            apply_keyboard_mode(app);
            show_held(window, None);
            clipboard::start(app);
            uplink::resume(app);
            pads::resume(app);
            hold_wifi(app, true);
            platform::keep_streaming(true);
        }
        News::Ended => stopped(app, window, "The machine ended the stream."),
        News::Failed(reason) => stopped(app, window, reason),
        News::Touched => window.global::<Session>().set_menu(SessionMenu::None),
    }
}

fn stopped(app: &Arc<App>, window: &AppWindow, reason: impl Into<SharedString>) {
    leave_modes(app, window);
    clipboard::stop(app);
    uplink::stop(app);
    pads::stop(app);
    hold_wifi(app, false);
    platform::keep_streaming(false);
    session::halt(app);
    touch_layer::lay(app, window);
    window.global::<Session>().set_stats(SharedString::default());
    show(window, SessionPhase::Failed, reason);
}

pub(super) fn disconnect(app: &Arc<App>, window: &AppWindow) {
    benchmark::leave(app);
    leave_modes(app, window);
    close_dialog(window);
    let global = window.global::<Session>();
    if global.get_phase() == SessionPhase::Live {
        app.record(Entry::user(Category::Connection, "Disconnected", global.get_machine().as_str()));
    }
    host::leave(app, window);
    usb::stop(app);
    clipboard::stop(app);
    uplink::stop(app);
    pads::stop(app);
    hold_wifi(app, false);
    platform::keep_streaming(false);
    global.set_keyboard(false);
    session::close(app);
    // Nothing else takes it away once the picture is gone, and it takes every finger.
    touch_layer::lay(app, window);
    show(window, SessionPhase::Closed, "");
    layout::leave(app, window);
}

fn leave_modes(app: &Arc<App>, window: &AppWindow) {
    release_mouse(app, window);
    game::leave(app, window);
    set_fullscreen(app, window, false);
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_disconnect, |app, w| disconnect(app, w));
}
