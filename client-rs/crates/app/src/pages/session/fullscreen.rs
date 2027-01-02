//! The whole screen for the picture, with the keys of the system.

use std::{cell::RefCell, sync::Arc};

use slint::ComponentHandle;

use super::hotkeys::act;
use crate::{app::App, pages::on, platform::{self, KeyGrab, window_handle}, ui::{AppWindow, Session}};

thread_local! {
    /// Belongs to the UI thread, as the system wants.
    static GRAB: RefCell<Option<KeyGrab>> = RefCell::default();
}

/// On iOS every app that fills the screen counts as fullscreen for the
/// toolkit, so what matters there is whether the bars are away.
pub fn is_fullscreen(window: &AppWindow) -> bool {
    if cfg!(target_os = "ios") { window.global::<Session>().get_fullscreen() } else { window.window().is_fullscreen() }
}

pub fn set_fullscreen(app: &App, window: &AppWindow, on: bool) {
    if is_fullscreen(window) != on {
        window.window().set_fullscreen(on);
        platform::fullscreen_changed(window, on);
    }
    window.global::<Session>().set_fullscreen(on);
    let media = app.remote.media();
    if let Some(media) = &media {
        media.set_keyboard(|k| k.fullscreen = on);
    }
    let grab = match (media.filter(|_| on), window_handle(window)) {
        (Some(media), Some(handle)) => {
            // The old one goes first: only one can exist.
            GRAB.take();
            let (app, media) = (app.me(), Arc::downgrade(&media));
            KeyGrab::start(handle, move |key, pressed| {
                let Some(media) = media.upgrade().filter(|m| m.grabs(key)) else { return false };
                if let (Some(hotkey), Some(app)) = (media.key(key, pressed), app.upgrade()) {
                    app.on_ui(move |app, window| act(app, window, hotkey));
                }
                true
            })
        }
        _ => None,
    };
    GRAB.set(grab);
}

#[cfg(target_os = "linux")]
pub(super) fn follow_focus(focused: bool) {
    GRAB.with_borrow(|grab| {
        if let Some(keys) = grab {
            keys.follow_focus(focused);
        }
    });
}

/// The window is about to go.
#[cfg(target_os = "linux")]
pub fn forget_grab() {
    GRAB.take();
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_toggle_fullscreen, |app, w| set_fullscreen(app, w, !is_fullscreen(w)));
}
