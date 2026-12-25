//! What a key does: which code the host gets, and which combinations are
//! this client's own.

use std::collections::BTreeSet;

/// Limelight.h: MODIFIER_*.
const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;
const META: u8 = 8;

const ESCAPE: u8 = 0x1B;
const F11: u8 = 0x7A;
const F4: u8 = 0x73;
const TAB: u8 = 0x09;
const SPACE: u8 = 0x20;
const LEFT_ALT: u8 = 0xA4;
const RIGHT_ALT: u8 = 0xA5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hotkey {
    Quit,
    Fullscreen,
    LeaveFullscreen,
    MouseMode,
    ReleaseMouse,
    Cursor,
    TypeClipboard,
    Stats,
    Microphone,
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
    /// Keys that write something go as what they write here.
    pub characters: bool,
}

/// The modifiers held on the host.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub win: bool,
}

/// The key that writes `c` on an American keyboard, without Shift.
pub fn key_of(c: char) -> Option<u8> {
    Some(match c {
        'a'..='z' | 'A'..='Z' | '0'..='9' => c.to_ascii_uppercase() as u8,
        ' ' => SPACE,
        ';' => 0xBA,
        '=' => 0xBB,
        ',' => 0xBC,
        '-' => 0xBD,
        '.' => 0xBE,
        '/' => 0xBF,
        '`' => 0xC0,
        '[' => 0xDB,
        '\\' => 0xDC,
        ']' => 0xDD,
        '\'' => 0xDE,
        _ => return None,
    })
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

    /// The modifiers held here, whatever they become.
    fn physical(&self) -> u8 {
        self.held.iter().fold(0, |all, key| all | modifier(self.sent(*key)))
    }

    pub fn held(&self) -> Held {
        let all = self.modifiers();
        Held { shift: all & SHIFT != 0, control: all & CONTROL != 0, alt: all & ALT != 0, win: all & META != 0 }
    }

    /// A key of the keyboard on the screen: as it is, and never a hotkey.
    pub fn press(&mut self, key: u8, pressed: bool) -> Vec<Stroke> {
        let changed = if pressed { self.held.insert(key) } else { self.held.remove(&key) };
        if changed { vec![Stroke { key, pressed, modifiers: self.modifiers() }] } else { Vec::new() }
    }

    /// Whether a key that writes `text` here goes as that text, and what has
    /// to be let go of before.
    pub fn types(&mut self, text: &str) -> Option<Vec<Stroke>> {
        if !self.characters || text.chars().any(char::is_control) {
            return None;
        }
        if self.held.iter().any(|key| self.sent(*key) == RIGHT_ALT) {
            // AltGr has done its work here.
            return Some(self.release_all());
        }
        (self.physical() & !SHIFT == 0).then(Vec::new)
    }

    /// Whether the system would act on the key before a window writes with it.
    pub fn is_for_system(&self, key: u8) -> bool {
        modifier(key) == META || key == LEFT_ALT || matches!(key, TAB | ESCAPE | SPACE | F4) && self.physical() & (ALT | CONTROL) != 0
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
            b'S' => Hotkey::Stats,
            b'I' => Hotkey::Microphone,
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
        let hotkey = self.hotkey(key, self.physical());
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
    fn characters_go_as_text_unless_they_are_shortcuts() {
        let mut keyboard = Keyboard::default();
        assert_eq!(keyboard.types("a"), None, "keys go as keys");
        keyboard.characters = true;
        keyboard.stroke(0xA0, true);
        assert_eq!(keyboard.types("A"), Some(Vec::new()));
        assert_eq!(keyboard.types("\r"), None);
        keyboard.stroke(0xA2, true);
        assert_eq!(keyboard.types("a"), None);
        assert!(keyboard.is_for_system(ESCAPE) && !keyboard.is_for_system(b'C'));
        keyboard.stroke(RIGHT_ALT, true);
        assert_eq!(keyboard.types("€").unwrap().len(), 3, "the host holds nothing while it is written");
        assert_eq!(keyboard.types("€"), Some(Vec::new()));
        assert!(!keyboard.is_for_system(TAB) && keyboard.is_for_system(LEFT_ALT));
    }

    #[test]
    fn keys_on_the_screen_join_those_held() {
        let mut keyboard = Keyboard { fullscreen: true, ..Keyboard::new(true) };
        assert_eq!(keyboard.press(0x5B, true), [Stroke { key: 0x5B, pressed: true, modifiers: META }], "not swapped");
        assert!(keyboard.press(0x5B, true).is_empty());
        assert_eq!(keyboard.held(), Held { win: true, ..Default::default() });
        assert_eq!(keyboard.press(F11, true).len(), 1, "no hotkey");
        assert_eq!(keyboard.press(0x5B, false), [Stroke { key: 0x5B, pressed: false, modifiers: 0 }]);
        assert!(keyboard.press(b'A', false).is_empty());
        assert_eq!((key_of('q'), key_of('\\'), key_of('я')), (Some(b'Q'), Some(0xDC), None));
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
