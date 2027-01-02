//! Events of the window, before the UI toolkit acts on them.

use std::sync::Arc;

use slint::ComponentHandle;

#[cfg(target_os = "linux")]
use super::{fullscreen, mouse};
use super::{hotkeys::act, keyboard::show_held, layout::arrange, mouse::release_mouse};
#[cfg(target_os = "linux")]
use crate::session;
#[cfg(not(target_os = "android"))]
use crate::pages::game;
use crate::{app::App, platform::{self, WindowEvent}, ui::{AppWindow, Dialog, Host, HostPage, Session, SessionMenu, Shell}};

/// Returns whether that is not to happen.
fn on_window_event(app: &Arc<App>, window: &AppWindow, event: WindowEvent) -> bool {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    if let WindowEvent::Placed | WindowEvent::Closing = event {
        platform::placement::changed(app, window, matches!(event, WindowEvent::Closing));
        // They are gone with the window, and what is on it has to go before.
        #[cfg(target_os = "linux")]
        if let WindowEvent::Closing = event {
            mouse::forget_capture();
            fullscreen::forget_grab();
            if let Some(media) = app.remote.media() {
                media.arrange(None, &[], window.window().scale_factor());
            }
            session::halt(app);
        }
        return false;
    }
    let Some(media) = app.remote.media() else { return false };
    match event {
        WindowEvent::Key { key, text, pressed } => {
            let busy = window.global::<Shell>().get_dialog() != Dialog::None || window.global::<Session>().get_menu() != SessionMenu::None || window.global::<Host>().get_page() != HostPage::Control;
            if busy && pressed {
                return false;
            }
            if pressed && text.is_some_and(|text| media.types(&text)) {
                return true;
            }
            let hotkey = key.and_then(|key| media.key(key, pressed));
            drop(media);
            if let Some(hotkey) = hotkey {
                act(app, window, hotkey);
            }
            return !busy;
        }
        WindowEvent::FocusLost => {
            media.release_keys();
            show_held(window, None);
            release_mouse(app, window);
            #[cfg(target_os = "linux")]
            fullscreen::follow_focus(false);
        }
        #[cfg(target_os = "linux")]
        WindowEvent::FocusGained => fullscreen::follow_focus(true),
        // After the toolkit has taken the new scale over.
        WindowEvent::Rescaled => app.on_ui(|app, window| arrange(app, window)),
        #[cfg(not(target_os = "android"))]
        WindowEvent::Touch { finger, phase, at } => {
            let scale = window.window().scale_factor();
            return game::touched(app, window, finger, phase, (at.0 / scale, at.1 / scale));
        }
        #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
        WindowEvent::Placed | WindowEvent::Closing => {}
    }
    false
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    let (this, weak) = (app.clone(), window.as_weak());
    platform::on_window_event(window, move |event| weak.upgrade().is_some_and(|window| on_window_event(&this, &window, event)));
}
