//! Keys and text for the machine, and the keyboard on the screen.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::settings::KeyboardMode;

use super::set;
use crate::{app::App, pages::on, session::{keyboard::key_of, media::Media}, ui::{AppWindow, HeldKeys, KeyboardMode as Mode, Session}};

pub fn show_mode(mode: KeyboardMode, window: &AppWindow) {
    window.global::<Session>().set_keyboard_mode(match mode {
        KeyboardMode::Keys => Mode::Keys,
        KeyboardMode::Characters => Mode::Characters,
        KeyboardMode::Clipboard => Mode::Clipboard,
    });
}

/// The keyboard on the screen shows what is held on the machine.
pub(super) fn show_held(window: &AppWindow, media: Option<&Media>) {
    let global = window.global::<Session>();
    let held = media.map(Media::held).unwrap_or_default();
    global.set_held(HeldKeys { shift: held.shift, control: held.control, alt: held.alt, win: held.win, caps: global.get_held().caps });
}

pub(super) fn release_keys(app: &App, window: &AppWindow) {
    let media = app.remote.media();
    if let Some(media) = &media {
        media.release_keys();
    }
    show_held(window, media.as_deref());
}

/// A key of the keyboard on the screen.
fn press_key(app: &App, window: &AppWindow, key: i32, pressed: bool) {
    const CAPS_LOCK: u8 = 0x14;
    let (Some(media), Ok(key)) = (app.remote.media(), u8::try_from(key)) else { return };
    media.press(key, pressed);
    show_held(window, Some(&media));
    if key == CAPS_LOCK && pressed {
        // Nobody says whether it is on there; this is what was done here.
        let global = window.global::<Session>();
        let held = global.get_held();
        global.set_held(HeldKeys { caps: !held.caps, ..held });
    }
}

/// Tells both ends how text is entered.
pub(super) fn apply_keyboard_mode(app: &Arc<App>) {
    let mode = app.settings().keyboard_mode;
    if let Some(media) = app.remote.media() {
        media.release_keys();
        media.set_keyboard(|k| k.characters = mode != KeyboardMode::Keys);
    }
    let Some(target) = app.remote.target() else { return };
    app.runtime.spawn(async move {
        let Some(agent) = &target.agent else { return };
        // A KVM and older agents have only one way.
        if let Err(error) = agent.paste_text(mode == KeyboardMode::Clipboard).await {
            tracing::debug!(target: "input", %error, "the way text is entered was not changed");
        }
    });
}

fn choose_keyboard_mode(app: &Arc<App>, window: &AppWindow, mode: Mode) {
    let mode = match mode {
        Mode::Keys => KeyboardMode::Keys,
        Mode::Characters => KeyboardMode::Characters,
        Mode::Clipboard => KeyboardMode::Clipboard,
    };
    set(app, window, |s| s.keyboard_mode = mode);
    apply_keyboard_mode(app);
    show_held(window, app.remote.media().as_deref());
}

/// What a phone's keyboard did to the field that always holds a space.
fn typed(media: &Media, text: &str) {
    match text.strip_prefix(' ') {
        Some("\n") => media.press_together(&[0x0D]),
        Some(typed) => {
            // With Ctrl held a letter is a shortcut, not a text.
            let key = typed.chars().next().and_then(key_of).filter(|_| media.held() != Default::default());
            match key {
                Some(key) => {
                    media.press(key, true);
                    media.press(key, false);
                }
                None => media.text(typed),
            }
        }
        // The space that is always there was erased.
        None => media.press_together(&[0x08]),
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_choose_keyboard_mode, |app, w, mode| choose_keyboard_mode(app, w, mode));
    on!(app, window, Session, on_press_key, |app, w, key, pressed| press_key(app, w, key, pressed));
    on!(app, window, Session, on_release_keys, |app, w| release_keys(app, w));
    on!(app, window, Session, on_typed, |app, _w, text| {
        if let Some(media) = app.remote.media() {
            typed(&media, &text);
        }
    });
}
