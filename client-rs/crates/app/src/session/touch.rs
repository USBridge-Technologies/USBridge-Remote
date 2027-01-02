//! A finger on the picture as a mouse: a tap clicks, holding still clicks
//! right, and moving drags.

use std::time::Duration;

use usbridge_rt::Instant;
use usbridge_stream::video::Input;

const HOLD: Duration = Duration::from_millis(500);
/// How far a finger may slip and still tap, in logical pixels.
const SLIP: f32 = 10.0;
const LEFT: i32 = 1;
const RIGHT: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finger {
    Down,
    Moved,
    Up,
    /// The system took the finger over.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Move,
    Press(i32),
    Release(i32),
}

/// Something the mouse does at a place in the window, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub act: Act,
    pub at: (f32, f32),
}

impl Step {
    pub fn scaled(self, scale: f32) -> Input {
        let (x, y) = ((self.at.0 * scale).round() as i32, (self.at.1 * scale).round() as i32);
        match self.act {
            Act::Move => Input::Moved { x, y },
            Act::Press(button) => Input::Pressed { x, y, button },
            Act::Release(button) => Input::Released { x, y, button },
        }
    }
}

struct Held {
    from: (f32, f32),
    since: Instant,
    dragging: bool,
}

#[derive(Default)]
pub struct Touch(Option<Held>);

impl Touch {
    pub fn act(&mut self, finger: Finger, at: (f32, f32), now: Instant) -> Vec<Step> {
        let step = |act| Step { act, at };
        if finger == Finger::Down {
            self.0 = Some(Held { from: at, since: now, dragging: false });
            return vec![step(Act::Move)];
        }
        let Some(held) = &mut self.0 else { return Vec::new() };
        if finger == Finger::Moved {
            if held.dragging {
                return vec![step(Act::Move)];
            }
            if (at.0 - held.from.0).hypot(at.1 - held.from.1) <= SLIP {
                return Vec::new();
            }
            held.dragging = true;
            return vec![Step { act: Act::Press(LEFT), at: held.from }, step(Act::Move)];
        }
        let Some(held) = self.0.take() else { return Vec::new() };
        if held.dragging {
            return vec![step(Act::Release(LEFT))];
        }
        if finger == Finger::Lost {
            return Vec::new();
        }
        let button = if now - held.since >= HOLD { RIGHT } else { LEFT };
        // Where the finger first met the glass is where it was aimed.
        [Act::Press(button), Act::Release(button)].map(|act| Step { act, at: held.from }).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Buttons pressed and let go, for events a number of milliseconds apart.
    fn acts(events: &[(Finger, f32, u64)]) -> Vec<Act> {
        let (mut touch, start) = (Touch::default(), Instant::now());
        events.iter().flat_map(|&(finger, x, ms)| touch.act(finger, (x, 0.0), start + Duration::from_millis(ms))).map(|s| s.act).collect()
    }

    #[test]
    fn a_tap_clicks_and_a_long_one_clicks_right() {
        assert_eq!(acts(&[(Finger::Down, 5.0, 0), (Finger::Moved, 9.0, 40), (Finger::Up, 9.0, 80)]), [Act::Move, Act::Press(LEFT), Act::Release(LEFT)]);
        assert_eq!(acts(&[(Finger::Down, 5.0, 0), (Finger::Up, 5.0, 600)]), [Act::Move, Act::Press(RIGHT), Act::Release(RIGHT)]);
    }

    #[test]
    fn moving_drags_from_where_it_began() {
        let mut touch = Touch::default();
        let now = Instant::now();
        touch.act(Finger::Down, (5.0, 5.0), now);
        let steps = touch.act(Finger::Moved, (50.0, 5.0), now);
        assert_eq!(steps[0], Step { act: Act::Press(LEFT), at: (5.0, 5.0) });
        assert_eq!(steps[1], Step { act: Act::Move, at: (50.0, 5.0) });
        assert_eq!(touch.act(Finger::Up, (60.0, 5.0), now)[0].act, Act::Release(LEFT));
    }

    #[test]
    fn a_lost_finger_leaves_nothing_pressed() {
        assert_eq!(acts(&[(Finger::Down, 0.0, 0), (Finger::Moved, 50.0, 10), (Finger::Lost, 50.0, 20)]), [Act::Move, Act::Press(LEFT), Act::Move, Act::Release(LEFT)]);
        assert_eq!(acts(&[(Finger::Down, 0.0, 0), (Finger::Lost, 0.0, 20), (Finger::Up, 0.0, 30)]), [Act::Move]);
    }
}
