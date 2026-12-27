//! Ctrl+V and the like in layouts without Latin letters, such as Russian or
//! Greek: the UI toolkit knows shortcuts by their letter only. The window of
//! the agent has this file too.

use std::cell::Cell;

use slint::{SharedString, Window, platform::WindowEvent, winit_030::winit::{event::{ElementState, WindowEvent as Event}, keyboard::{Key, KeyCode, ModifiersState, PhysicalKey}}};

thread_local! {
    static HELD: Cell<ModifiersState> = Cell::default();
}

/// The Latin letter on the key, when it `typed` one of another alphabet.
fn letter(typed: &str, key: KeyCode) -> Option<&'static str> {
    use KeyCode::*;
    if !typed.chars().next()?.is_alphabetic() || typed.is_ascii() {
        return None;
    }
    Some(match key {
        KeyA => "a", KeyB => "b", KeyC => "c", KeyD => "d", KeyE => "e", KeyF => "f", KeyG => "g", KeyH => "h", KeyI => "i",
        KeyJ => "j", KeyK => "k", KeyL => "l", KeyM => "m", KeyN => "n", KeyO => "o", KeyP => "p", KeyQ => "q", KeyR => "r",
        KeyS => "s", KeyT => "t", KeyU => "u", KeyV => "v", KeyW => "w", KeyX => "x", KeyY => "y", KeyZ => "z",
        _ => return None,
    })
}

/// With AltGr, which is both, letters are typed.
fn commands(held: ModifiersState) -> bool {
    !held.alt_key() && if cfg!(target_vendor = "apple") { held.super_key() } else { held.control_key() }
}

/// Whether the toolkit was given the Latin letter in place of this event.
pub fn hear(window: &Window, event: &Event) -> bool {
    let event = match event {
        Event::ModifiersChanged(held) => {
            HELD.set(held.state());
            return false;
        }
        Event::KeyboardInput { event, is_synthetic: false, .. } if commands(HELD.get()) => event,
        _ => return false,
    };
    let (Key::Character(typed), PhysicalKey::Code(key)) = (&event.logical_key, event.physical_key) else { return false };
    let Some(text) = letter(typed, key).map(SharedString::from) else { return false };
    window.dispatch_event(match event.state {
        ElementState::Released => WindowEvent::KeyReleased { text },
        ElementState::Pressed if event.repeat => WindowEvent::KeyPressRepeated { text },
        ElementState::Pressed => WindowEvent::KeyPressed { text },
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_alphabets_have_the_letters_of_their_keys() {
        for (typed, key, latin) in [("м", KeyCode::KeyV, "v"), ("М", KeyCode::KeyV, "v"), ("с", KeyCode::KeyC, "c"), ("ч", KeyCode::KeyX, "x"), ("ω", KeyCode::KeyV, "v")] {
            assert_eq!(letter(typed, key), Some(latin));
        }
        // Latin layouts put letters elsewhere, and theirs count.
        for (typed, key) in [("a", KeyCode::KeyQ), ("v", KeyCode::KeyV), ("ж", KeyCode::Semicolon), ("1", KeyCode::Digit1), ("", KeyCode::KeyV)] {
            assert_eq!(letter(typed, key), None);
        }
    }

    #[test]
    fn letters_typed_with_alt_gr_stay() {
        let command = if cfg!(target_vendor = "apple") { ModifiersState::SUPER } else { ModifiersState::CONTROL };
        assert!(commands(command) && commands(command | ModifiersState::SHIFT));
        assert!(!commands(command | ModifiersState::ALT) && !commands(ModifiersState::empty()));
    }
}
