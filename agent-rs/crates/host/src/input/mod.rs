//! Presses keys and moves the mouse for somebody far away.

mod keys;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;

use std::{io, time::{Duration, Instant}};

pub use keys::{ENTER, Key, TAB, find};
pub use platform::{layout, set_layout};

/// Places on a screen are told from 0 to this.
pub const FAR: u16 = 32767;

/// A screen among all of them, in real pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    /// The pixel at a place told from 0 to `FAR`.
    pub fn at(self, x: u16, y: u16) -> (i32, i32) {
        let along = |place: u16, length: i32| (i64::from(place.min(FAR)) * i64::from((length - 1).max(0)) / i64::from(FAR)) as i32;
        (self.x + along(x, self.width), self.y + along(y, self.height))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    const ALL: [Self; 3] = [Self::Left, Self::Right, Self::Middle];

    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// How the system is told.
pub trait Hand: Send {
    fn key(&mut self, key: &Key, down: bool) -> io::Result<()>;
    /// Without line ends, which are keys.
    fn text(&mut self, text: &str) -> io::Result<()>;
    fn button(&mut self, button: Button, down: bool) -> io::Result<()>;
    fn move_by(&mut self, x: i32, y: i32) -> io::Result<()>;
    /// From 0 to `FAR` on the given screen, or on the main one.
    fn move_to(&mut self, x: u16, y: u16, on: Option<Area>) -> io::Result<()>;
    fn wheel(&mut self, clicks: i32) -> io::Result<()>;
}

/// Who holds a button down.
struct Held {
    by: u64,
    at: (u16, u16),
    since: Instant,
}

pub struct Input {
    hand: Box<dyn Hand>,
    down: u8,
    held: Option<Held>,
}

fn unknown(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("there is no such {what}"))
}

impl Input {
    /// The keyboard and mouse of this computer.
    pub fn real() -> Self {
        Self::new(Box::new(platform::System::default()))
    }

    pub fn new(hand: Box<dyn Hand>) -> Self {
        Self { hand, down: 0, held: None }
    }

    /// Keys have the numbers USB keyboards use.
    pub fn key(&mut self, code: u8) -> io::Result<()> {
        let key = find(code).ok_or_else(|| unknown("key"))?;
        self.hand.key(key, true)?;
        self.hand.key(key, false)
    }

    /// `modifiers` are the bits of a USB keyboard's first byte.
    pub fn combination(&mut self, modifiers: u8, code: u8) -> io::Result<()> {
        let held: Vec<&Key> = (0..8).filter(|bit| modifiers & (1 << bit) != 0).filter_map(|bit| find(224 + bit)).collect();
        let pressed = held.iter().try_for_each(|key| self.hand.key(key, true)).and_then(|()| self.key(code));
        // Whatever went wrong, no key stays down.
        let released = held.iter().rev().map(|key| self.hand.key(key, false)).fold(Ok(()), io::Result::and);
        pressed.and(released)
    }

    pub fn text(&mut self, text: &str) -> io::Result<()> {
        let text = text.replace("\r\n", "\n");
        for part in text.split_inclusive(['\n', '\r', '\t']) {
            let end = part.chars().next_back().filter(|c| c.is_control());
            let plain = part.trim_end_matches(['\n', '\r', '\t']);
            if !plain.is_empty() {
                self.hand.text(plain)?;
            }
            match end {
                Some('\t') => self.key(TAB)?,
                Some(_) => self.key(ENTER)?,
                None => {}
            }
        }
        Ok(())
    }

    pub fn move_by(&mut self, x: i32, y: i32) -> io::Result<()> {
        if (x, y) == (0, 0) { Ok(()) } else { self.hand.move_by(x, y) }
    }

    /// 1 is the left button, 2 the right and 3 the middle one.
    pub fn click(&mut self, number: u8) -> io::Result<()> {
        let button = *Button::ALL.get(usize::from(number).wrapping_sub(1)).ok_or_else(|| unknown("button"))?;
        self.hand.button(button, true)?;
        self.hand.button(button, false)
    }

    pub fn wheel(&mut self, clicks: i32) -> io::Result<()> {
        if clicks == 0 { Ok(()) } else { self.hand.wheel(clicks) }
    }

    /// Where the pointer is now and which buttons are down, as `by` says.
    pub fn point(&mut self, by: u64, down: u8, (x, y): (u16, u16), wheel: i32, on: Option<Area>) -> io::Result<()> {
        self.held = (down != 0).then(|| Held { by, at: (x, y), since: Instant::now() });
        self.hand.move_to(x, y, on)?;
        for button in Button::ALL {
            let (was, is) = (self.down & button.bit() != 0, down & button.bit() != 0);
            if was != is {
                self.hand.button(button, is)?;
                self.down ^= button.bit();
            }
        }
        self.wheel(wheel)
    }

    pub fn holds(&self, who: u64) -> bool {
        self.held.as_ref().is_some_and(|h| h.by == who)
    }

    /// Lets go what somebody who is gone held down. Nothing, if somebody else
    /// holds it now or it changed within `for_at_least`.
    pub fn let_go(&mut self, who: Option<u64>, for_at_least: Duration) -> io::Result<()> {
        match &self.held {
            Some(held) if who.is_none_or(|who| who == held.by) && held.since.elapsed() >= for_at_least => {
                let (by, at) = (held.by, held.at);
                tracing::info!(target: "input", "nobody holds the mouse button any more");
                self.point(by, 0, at, 0, None)
            }
            _ => Ok(()),
        }
    }
}

/// Does nothing but remember, for tests.
#[derive(Default, Clone)]
pub struct Notes(pub std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl Notes {
    fn note(&self, what: String) -> io::Result<()> {
        self.0.lock().expect("nobody panics here").push(what);
        Ok(())
    }

    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().expect("nobody panics here"))
    }
}

fn sign(down: bool) -> char {
    if down { '+' } else { '-' }
}

impl Hand for Notes {
    fn key(&mut self, key: &Key, down: bool) -> io::Result<()> {
        self.note(format!("{}{}", sign(down), key.code))
    }
    fn text(&mut self, text: &str) -> io::Result<()> {
        self.note(format!("{text:?}"))
    }
    fn button(&mut self, button: Button, down: bool) -> io::Result<()> {
        self.note(format!("{}{button:?}", sign(down)))
    }
    fn move_by(&mut self, x: i32, y: i32) -> io::Result<()> {
        self.note(format!("by {x} {y}"))
    }
    fn move_to(&mut self, x: u16, y: u16, _: Option<Area>) -> io::Result<()> {
        self.note(format!("to {x} {y}"))
    }
    fn wheel(&mut self, clicks: i32) -> io::Result<()> {
        self.note(format!("wheel {clicks}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> (Input, Notes) {
        let notes = Notes::default();
        (Input::new(Box::new(notes.clone())), notes)
    }

    #[test]
    fn a_combination_leaves_no_key_down() {
        let (mut input, notes) = input();
        input.combination(0b100_0001, 6).unwrap();
        assert_eq!(notes.take(), ["+224", "+230", "+6", "-6", "-230", "-224"]);
        assert!(input.combination(1, 250).is_err());
        assert_eq!(notes.take(), ["+224", "-224"]);
    }

    #[test]
    fn lines_end_with_a_key() {
        let (mut input, notes) = input();
        input.text("Привет\r\na\tb").unwrap();
        assert_eq!(notes.take(), ["\"Привет\"", "+40", "-40", "\"a\"", "+43", "-43", "\"b\""]);
    }

    #[test]
    fn buttons_change_only_when_they_do() {
        let (mut input, notes) = input();
        for (down, x) in [(1, 5), (1, 6), (3, 6), (2, 6)] {
            input.point(7, down, (x, 0), 0, None).unwrap();
        }
        assert_eq!(notes.take(), ["to 5 0", "+Left", "to 6 0", "to 6 0", "+Right", "to 6 0", "-Left"]);
        assert!(input.holds(7) && !input.holds(8));
        input.let_go(Some(8), Duration::ZERO).unwrap();
        input.let_go(None, Duration::from_secs(9)).unwrap();
        assert!(notes.take().is_empty(), "somebody else's, or too soon");
        input.let_go(Some(7), Duration::ZERO).unwrap();
        assert_eq!(notes.take(), ["to 6 0", "-Right"]);
        input.let_go(None, Duration::ZERO).unwrap();
        assert!(notes.take().is_empty());
        input.click(3).unwrap();
        assert!(input.click(0).is_err() && input.click(4).is_err());
        assert_eq!(notes.take(), ["+Middle", "-Middle"]);
    }

    #[test]
    fn the_edges_are_on_the_screen() {
        let screen = Area { x: -1920, y: 100, width: 1920, height: 1080 };
        assert_eq!(screen.at(0, 0), (-1920, 100));
        assert_eq!(screen.at(FAR, u16::MAX), (-1, 1179));
        assert_eq!(Area { width: 0, height: 0, ..screen }.at(FAR, FAR), (-1920, 100));
    }
}
