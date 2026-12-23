//! What a key does: which code the host gets, and which combinations are
//! this client's own.

use std::collections::BTreeSet;

use slint::winit_030::winit::keyboard::KeyCode;

/// Limelight.h: MODIFIER_*.
const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;
const META: u8 = 8;

const ESCAPE: u8 = 0x1B;
const F11: u8 = 0x7A;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    Quit,
    Fullscreen,
    LeaveFullscreen,
    MouseMode,
    ReleaseMouse,
    Cursor,
    TypeClipboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stroke {
    pub key: u8,
    pub pressed: bool,
    pub modifiers: u8,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub strokes: Vec<Stroke>,
    pub hotkey: Option<Hotkey>,
}

/// The keys held on the host.
#[derive(Debug, Default)]
pub struct Keyboard {
    held: BTreeSet<u8>,
    swap_win_alt: bool,
    pub fullscreen: bool,
}

fn modifier(key: u8) -> u8 {
    match key {
        0x10 | 0xA0 | 0xA1 => SHIFT,
        0x11 | 0xA2 | 0xA3 => CONTROL,
        0x12 | 0xA4 | 0xA5 => ALT,
        0x5B | 0x5C => META,
        _ => 0,
    }
}

/// The strokes that press `keys` together and let go, as they are.
pub fn combination(keys: &[u8]) -> Vec<Stroke> {
    let mut keyboard = Keyboard::default();
    let mut strokes = Vec::new();
    for key in keys {
        keyboard.held.insert(*key);
        strokes.push(Stroke { key: *key, pressed: true, modifiers: keyboard.modifiers() });
    }
    strokes.extend(keyboard.release_all());
    strokes
}

impl Keyboard {
    pub fn new(swap_win_alt: bool) -> Self {
        Self { swap_win_alt, ..Default::default() }
    }

    fn sent(&self, key: u8) -> u8 {
        match key {
            _ if !self.swap_win_alt => key,
            0x5B => 0xA4,
            0x5C => 0xA5,
            0xA4 | 0x12 => 0x5B,
            0xA5 => 0x5C,
            _ => key,
        }
    }

    fn modifiers(&self) -> u8 {
        self.held.iter().fold(0, |all, key| all | modifier(*key))
    }

    fn hotkey(&self, key: u8, physical: u8) -> Option<Hotkey> {
        if self.fullscreen && (key == F11 || key == ESCAPE && physical == CONTROL) {
            return Some(Hotkey::LeaveFullscreen);
        }
        if physical != SHIFT | CONTROL | ALT {
            return None;
        }
        Some(match key {
            b'Q' => Hotkey::Quit,
            b'X' => Hotkey::Fullscreen,
            b'M' => Hotkey::MouseMode,
            b'Z' => Hotkey::ReleaseMouse,
            b'N' => Hotkey::Cursor,
            b'V' => Hotkey::TypeClipboard,
            _ => return None,
        })
    }

    /// `key` is the one pressed here, a Windows virtual-key code.
    pub fn stroke(&mut self, key: u8, pressed: bool) -> Outcome {
        let sent = self.sent(key);
        if !pressed {
            // The press of a hotkey, or one from before the focus, never went out.
            if !self.held.remove(&sent) {
                return Outcome::default();
            }
            return Outcome { strokes: vec![Stroke { key: sent, pressed, modifiers: self.modifiers() }], hotkey: None };
        }
        if self.held.contains(&sent) {
            // The host repeats held keys itself.
            return Outcome::default();
        }
        // Combinations go by the keys pressed here, whatever they become.
        let physical = self.held.iter().fold(0, |all, key| all | modifier(self.sent(*key)));
        let hotkey = self.hotkey(key, physical);
        if hotkey.is_some() {
            // Their releases may go to another window.
            return Outcome { strokes: self.release_all(), hotkey };
        }
        self.held.insert(sent);
        Outcome { strokes: vec![Stroke { key: sent, pressed, modifiers: self.modifiers() }], hotkey: None }
    }

    pub fn release_all(&mut self) -> Vec<Stroke> {
        let mut strokes = Vec::new();
        while let Some(key) = self.held.pop_last() {
            strokes.push(Stroke { key, pressed: false, modifiers: self.modifiers() });
        }
        strokes
    }
}

/// Keys go by their place, as the host applies its own layout.
pub fn virtual_key(code: KeyCode) -> Option<u8> {
    use KeyCode::*;
    Some(match code {
        Backspace => 0x08, Tab => 0x09, Enter => 0x0D, Pause => 0x13, CapsLock => 0x14, KanaMode => 0x15, Escape => ESCAPE,
        Convert => 0x1C, NonConvert => 0x1D, Space => 0x20, PageUp => 0x21, PageDown => 0x22, End => 0x23, Home => 0x24,
        ArrowLeft => 0x25, ArrowUp => 0x26, ArrowRight => 0x27, ArrowDown => 0x28, PrintScreen => 0x2C, Insert => 0x2D, Delete => 0x2E,
        Digit0 => b'0', Digit1 => b'1', Digit2 => b'2', Digit3 => b'3', Digit4 => b'4', Digit5 => b'5', Digit6 => b'6', Digit7 => b'7', Digit8 => b'8', Digit9 => b'9',
        KeyA => b'A', KeyB => b'B', KeyC => b'C', KeyD => b'D', KeyE => b'E', KeyF => b'F', KeyG => b'G', KeyH => b'H', KeyI => b'I',
        KeyJ => b'J', KeyK => b'K', KeyL => b'L', KeyM => b'M', KeyN => b'N', KeyO => b'O', KeyP => b'P', KeyQ => b'Q', KeyR => b'R',
        KeyS => b'S', KeyT => b'T', KeyU => b'U', KeyV => b'V', KeyW => b'W', KeyX => b'X', KeyY => b'Y', KeyZ => b'Z',
        SuperLeft => 0x5B, SuperRight => 0x5C, ContextMenu => 0x5D,
        Numpad0 => 0x60, Numpad1 => 0x61, Numpad2 => 0x62, Numpad3 => 0x63, Numpad4 => 0x64,
        Numpad5 => 0x65, Numpad6 => 0x66, Numpad7 => 0x67, Numpad8 => 0x68, Numpad9 => 0x69,
        NumpadMultiply => 0x6A, NumpadAdd => 0x6B, NumpadSubtract => 0x6D, NumpadDecimal => 0x6E, NumpadDivide => 0x6F, NumpadEnter => 0x0D,
        F1 => 0x70, F2 => 0x71, F3 => 0x72, F4 => 0x73, F5 => 0x74, F6 => 0x75, F7 => 0x76, F8 => 0x77, F9 => 0x78, F10 => 0x79, F11 => self::F11, F12 => 0x7B,
        F13 => 0x7C, F14 => 0x7D, F15 => 0x7E, F16 => 0x7F, F17 => 0x80, F18 => 0x81, F19 => 0x82, F20 => 0x83, F21 => 0x84, F22 => 0x85, F23 => 0x86, F24 => 0x87,
        NumLock => 0x90, ScrollLock => 0x91,
        ShiftLeft => 0xA0, ShiftRight => 0xA1, ControlLeft => 0xA2, ControlRight => 0xA3, AltLeft => 0xA4, AltRight => 0xA5,
        AudioVolumeMute => 0xAD, AudioVolumeDown => 0xAE, AudioVolumeUp => 0xAF, MediaTrackNext => 0xB0, MediaTrackPrevious => 0xB1, MediaStop => 0xB2, MediaPlayPause => 0xB3,
        Semicolon => 0xBA, Equal => 0xBB, Comma => 0xBC, Minus => 0xBD, Period => 0xBE, Slash => 0xBF, Backquote => 0xC0,
        BracketLeft => 0xDB, Backslash => 0xDC, BracketRight => 0xDD, Quote => 0xDE, IntlBackslash => 0xE2,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(key: u8, pressed: bool, modifiers: u8) -> Outcome {
        Outcome { strokes: vec![Stroke { key, pressed, modifiers }], hotkey: None }
    }

    #[test]
    fn modifiers_follow_the_held_keys() {
        let mut keyboard = Keyboard::default();
        assert_eq!(keyboard.stroke(0xA0, true), send(0xA0, true, SHIFT));
        assert_eq!(keyboard.stroke(b'A', true), send(b'A', true, SHIFT));
        assert_eq!(keyboard.stroke(b'A', true), Outcome::default(), "repeats stay here");
        assert_eq!(keyboard.stroke(0xA0, false), send(0xA0, false, 0));
        assert_eq!(keyboard.release_all(), [Stroke { key: b'A', pressed: false, modifiers: 0 }]);
        assert_eq!(keyboard.stroke(b'A', false), Outcome::default());
    }

    #[test]
    fn a_hotkey_releases_what_the_host_holds() {
        let mut keyboard = Keyboard::default();
        for key in [0xA2, 0xA4, 0xA0] {
            keyboard.stroke(key, true);
        }
        let outcome = keyboard.stroke(b'X', true);
        assert_eq!(outcome.hotkey, Some(Hotkey::Fullscreen));
        assert_eq!(outcome.strokes.len(), 3);
        assert!(outcome.strokes.iter().all(|s| !s.pressed && s.key != b'X'));
        assert_eq!(keyboard.stroke(b'X', false), Outcome::default());
    }

    #[test]
    fn combinations_are_pressed_in_order_and_let_go() {
        let strokes = combination(&[0xA2, 0xA0, b'N']);
        assert_eq!(strokes[2], Stroke { key: b'N', pressed: true, modifiers: CONTROL | SHIFT });
        assert_eq!(strokes.len(), 6);
        assert!(strokes[3..].iter().all(|s| !s.pressed));
        assert_eq!(strokes[5].modifiers, 0);
    }

    #[test]
    fn swapped_keys_still_make_hotkeys() {
        let mut keyboard = Keyboard::new(true);
        assert_eq!(keyboard.stroke(0xA4, true), send(0x5B, true, META));
        keyboard.stroke(0xA2, true);
        keyboard.stroke(0xA0, true);
        assert_eq!(keyboard.stroke(b'Q', true).hotkey, Some(Hotkey::Quit));
        assert_eq!(keyboard.stroke(0x5B, true), send(0xA4, true, ALT));
    }

    #[test]
    fn fullscreen_can_be_left_with_one_key() {
        let mut keyboard = Keyboard::default();
        assert_eq!(keyboard.stroke(F11, true).hotkey, None);
        let mut keyboard = Keyboard { fullscreen: true, ..Default::default() };
        assert_eq!(keyboard.stroke(F11, true).hotkey, Some(Hotkey::LeaveFullscreen));
        assert_eq!(keyboard.stroke(ESCAPE, true).hotkey, None);
    }
}
