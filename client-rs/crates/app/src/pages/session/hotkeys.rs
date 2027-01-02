//! What the combinations of keys do that are not for the machine.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_stream::uplink::Takes;

use super::{clipboard::type_clipboard, cursors::next_cursors, fullscreen::{is_fullscreen, set_fullscreen}, keyboard::show_held, lifecycle::disconnect, mouse::{release_mouse, toggle_capture}, statistics::set_stats};
use crate::{app::App, session::{keyboard::Hotkey, uplink}, ui::{AppWindow, Host}};

pub(super) fn act(app: &Arc<App>, window: &AppWindow, hotkey: Hotkey) {
    // It has let go of the others.
    show_held(window, None);
    match hotkey {
        Hotkey::Quit => disconnect(app, window),
        Hotkey::Fullscreen => set_fullscreen(app, window, !is_fullscreen(window)),
        Hotkey::LeaveFullscreen => set_fullscreen(app, window, false),
        Hotkey::MouseMode => toggle_capture(app, window),
        Hotkey::ReleaseMouse => release_mouse(app, window),
        Hotkey::Cursor => next_cursors(app, window),
        Hotkey::TypeClipboard => type_clipboard(app),
        Hotkey::Stats => set_stats(app, window, |s| s.shown = !s.shown),
        Hotkey::Microphone => toggle_microphone(app, window),
    }
}

fn toggle_microphone(app: &Arc<App>, window: &AppWindow) {
    let here = uplink::here(app);
    if !here.supported.contains(Takes::MICROPHONE) {
        return app.notify("The microphone of this system cannot be sent yet.");
    }
    if here.profile.is_none() {
        return app.notify("The machine has not said yet what it can take. Try again in a moment.");
    }
    // Off is always possible.
    let refusal = here.refusal(Takes::MICROPHONE, window.global::<Host>().get_kvm()).filter(|_| !here.on.contains(uplink::MICROPHONE));
    app.notify(match refusal {
        Some(reason) => reason,
        None if uplink::toggle(app, uplink::MICROPHONE) => "The microphone is on: the machine hears you.",
        None => "The microphone is off.",
    });
}
