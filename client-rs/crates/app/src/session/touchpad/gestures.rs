//! What fingers on the picture mean when it is a touchpad: one moves the
//! cursor, taps, holds for a right click, and drags after a tap, unless it is
//! to be the mouse itself. Lifted while it moves, it throws the cursor. Two
//! scroll when they come down close together, and zoom when far apart.

use std::time::Duration;

use usbridge_core::game::Phase;
use usbridge_rt::Instant;

use crate::session::touch::{Step, Touch};

/// A finger that rests is never quite still, in logical pixels.
const STILL: f32 = 4.0;
/// How far a finger may slip and still tap.
const SLIP: f32 = 12.0;
const TAP: Duration = Duration::from_millis(500);
const HOLD: Duration = Duration::from_secs(1);
/// The button stays down for this long after a tap: a finger that is back by
/// then drags with it.
const BACK: Duration = Duration::from_millis(300);
/// Without a gap between two clicks the host may take them for three.
const GAP: Duration = Duration::from_millis(50);
/// A finger that is lifted while it moves throws the cursor, which slows down
/// as in the Go client: to 0.92 in 16 ms.
const STEP: Duration = Duration::from_millis(8);
const SLOWS: f32 = 0.96;
/// Of the finger's speed, which is that of its last moments.
const THROWN: f32 = 0.5;
const LATELY: Duration = Duration::from_millis(50);
/// In logical pixels for each step: where a throw begins, and where it ends.
const THROW: f32 = 1.0;
const REST: f32 = 0.15;
const APART: f32 = 108.0;
/// A click of the wheel is 120.
const WHEEL: f32 = 12.0;
pub const LEFT: i32 = 1;
pub const RIGHT: i32 = 3;

type Point = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Move(Point),
    Button { button: i32, pressed: bool },
    /// In 120ths of a click of the wheel, up.
    Scroll(i32),
    /// The fingers went from around one place to another, and are this many
    /// times as far apart.
    Zoom { by: f32, from: Point, to: Point },
    /// The finger itself is the mouse.
    There(Step),
    /// Tells the finger that it was held for long enough.
    Buzz,
}

const fn button(button: i32, pressed: bool) -> Act {
    Act::Button { button, pressed }
}

struct One {
    from: Point,
    last: Point,
    /// Where it was lately.
    trail: Vec<(Instant, Point)>,
    since: Instant,
    moving: bool,
    slipped: bool,
    /// It came back after a tap, and the button is still down.
    drags: bool,
    buzzed: bool,
}

impl One {
    fn mark(&mut self, now: Instant, at: Point) {
        self.trail.retain(|(when, _)| *when + LATELY >= now);
        self.trail.push((now, at));
    }

    /// How far the cursor goes in the first step after the finger.
    fn throw(&mut self, now: Instant) -> Option<Point> {
        let last = self.last;
        self.mark(now, last);
        let (since, from) = *self.trail.first()?;
        let steps = (now - since).max(STEP).as_secs_f32() / STEP.as_secs_f32();
        let step = ((last.0 - from.0) / steps * THROWN, (last.1 - from.1) / steps * THROWN);
        (self.moving && !self.drags && step.0.hypot(step.1) > THROW).then_some(step)
    }
}

/// The cursor goes on by itself.
struct Glide {
    step: Point,
    at: Instant,
}

struct Two {
    zooms: bool,
    apart: f32,
    middle: Point,
    /// What was not enough to scroll yet.
    rest: f32,
}

enum State {
    One(One),
    There(Touch),
    Two(Two),
    /// Until all fingers are gone.
    Over,
}

#[derive(Default)]
pub struct Gestures {
    /// One finger is the mouse at its place, and does not move the cursor.
    there: bool,
    fingers: Vec<(i32, Point)>,
    state: Option<State>,
    /// The button of a tap goes up.
    release: Option<Instant>,
    /// The second click of two.
    again: Option<Instant>,
    glide: Option<Glide>,
}

/// What is held is let go of.
fn lose(touch: &mut Touch, at: Point, now: Instant) -> impl Iterator<Item = Act> {
    touch.act(Phase::Lost, at, now).into_iter().map(Act::There)
}

impl Gestures {
    /// For fingers to come.
    pub fn set_there(&mut self, on: bool) {
        self.there = on;
    }

    /// `at` is in logical pixels.
    pub fn touch(&mut self, finger: i32, phase: Phase, at: Point, now: Instant) -> Vec<Act> {
        let mut acts = self.tick(now);
        if phase == Phase::Down {
            self.glide = None;
        }
        match phase {
            Phase::Down => self.down(finger, at, now, &mut acts),
            Phase::Moved => self.moved(finger, at, now, &mut acts),
            Phase::Up | Phase::Lost => self.up(finger, phase, at, now, &mut acts),
        }
        acts
    }

    /// When `tick` has something to do.
    pub fn next(&self) -> Option<Instant> {
        let hold = match &self.state {
            Some(State::One(one)) if !one.slipped && !one.drags && !one.buzzed => Some(one.since + HOLD),
            _ => None,
        };
        [self.release, self.again, hold, self.glide.as_ref().map(|g| g.at)].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Act> {
        let mut acts = Vec::new();
        if self.release.take_if(|at| *at <= now).is_some() {
            acts.push(button(LEFT, false));
        }
        if self.again.take_if(|at| *at <= now).is_some() {
            acts.extend([button(LEFT, true), button(LEFT, false)]);
        }
        if let Some(glide) = self.glide.as_mut().filter(|g| g.at <= now) {
            acts.push(Act::Move(glide.step));
            glide.step = (glide.step.0 * SLOWS, glide.step.1 * SLOWS);
            glide.at = now + STEP;
            if glide.step.0.hypot(glide.step.1) < REST {
                self.glide = None;
            }
        }
        if let Some(State::One(one)) = &mut self.state && !one.slipped && !one.drags && !one.buzzed && now >= one.since + HOLD {
            one.buzzed = true;
            acts.push(Act::Buzz);
        }
        acts
    }

    /// Forgets the fingers and lets go of the button.
    pub fn stop(&mut self) -> Vec<Act> {
        let held = self.release.take().is_some() || matches!(&self.state, Some(State::One(one)) if one.drags);
        let mut acts = if held { vec![button(LEFT, false)] } else { Vec::new() };
        if let Some(State::There(mut touch)) = self.state.take() && let [(_, at), ..] = self.fingers[..] {
            acts.extend(lose(&mut touch, at, Instant::now()));
        }
        *self = Self { there: self.there, ..Self::default() };
        acts
    }

    fn pair(&self) -> Option<(f32, Point)> {
        let [(_, a), (_, b), ..] = self.fingers[..] else { return None };
        Some(((a.0 - b.0).hypot(a.1 - b.1), ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)))
    }

    fn down(&mut self, finger: i32, at: Point, now: Instant, acts: &mut Vec<Act>) {
        self.fingers.retain(|(id, _)| *id != finger);
        self.fingers.push((finger, at));
        if self.fingers.len() == 1 && self.there {
            let mut touch = Touch::default();
            acts.extend(touch.act(Phase::Down, at, now).into_iter().map(Act::There));
            self.state = Some(State::There(touch));
        } else if self.fingers.len() == 1 {
            let drags = self.release.take().is_some();
            self.state = Some(State::One(One { from: at, last: at, trail: vec![(now, at)], since: now, moving: false, slipped: false, drags, buzzed: false }));
        } else if let Some((apart, middle)) = self.pair() {
            let first = self.fingers[0].1;
            match &mut self.state {
                Some(State::One(one)) if one.drags => acts.push(button(LEFT, false)),
                Some(State::One(_)) => {}
                Some(State::There(touch)) => acts.extend(lose(touch, first, now)),
                _ => return,
            }
            self.state = Some(State::Two(Two { zooms: apart >= APART, apart, middle, rest: 0.0 }));
        }
    }

    fn moved(&mut self, finger: i32, at: Point, now: Instant, acts: &mut Vec<Act>) {
        let Some(known) = self.fingers.iter_mut().find(|(id, _)| *id == finger) else { return };
        known.1 = at;
        let pair = self.pair();
        match &mut self.state {
            Some(State::One(one)) => {
                one.mark(now, at);
                let far = (at.0 - one.from.0).hypot(at.1 - one.from.1);
                one.moving |= far > STILL;
                one.slipped |= far > SLIP;
                if one.moving && at != one.last {
                    acts.push(Act::Move((at.0 - one.last.0, at.1 - one.last.1)));
                    one.last = at;
                }
            }
            Some(State::There(touch)) => acts.extend(touch.act(Phase::Moved, at, now).into_iter().map(Act::There)),
            Some(State::Two(two)) => {
                let Some((apart, middle)) = pair else { return };
                if two.zooms {
                    if apart > 0.0 && two.apart > 0.0 {
                        acts.push(Act::Zoom { by: apart / two.apart, from: two.middle, to: middle });
                    }
                } else {
                    two.rest += (middle.1 - two.middle.1) * WHEEL;
                    let whole = two.rest.trunc();
                    if whole != 0.0 {
                        two.rest -= whole;
                        acts.push(Act::Scroll(whole as i32));
                    }
                }
                (two.apart, two.middle) = (apart, middle);
            }
            _ => {}
        }
    }

    fn up(&mut self, finger: i32, phase: Phase, at: Point, now: Instant, acts: &mut Vec<Act>) {
        let count = self.fingers.len();
        self.fingers.retain(|(id, _)| *id != finger);
        if self.fingers.len() == count {
            return;
        }
        let state = self.state.take();
        if !self.fingers.is_empty() {
            self.state = Some(State::Over);
            return;
        }
        let mut one = match state {
            Some(State::One(one)) => one,
            Some(State::There(mut touch)) => return acts.extend(touch.act(phase, at, now).into_iter().map(Act::There)),
            _ => return,
        };
        let lifted = phase == Phase::Up;
        let taps = lifted && !one.slipped && now - one.since < TAP;
        if one.drags {
            acts.push(button(LEFT, false));
            self.again = taps.then_some(now + GAP);
        } else if taps {
            acts.push(button(LEFT, true));
            self.release = Some(now + BACK);
        } else if lifted && one.buzzed && !one.slipped {
            acts.extend([button(RIGHT, true), button(RIGHT, false)]);
        } else if lifted && let Some(step) = one.throw(now) {
            self.glide = Some(Glide { step, at: now + STEP });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: Act = button(LEFT, true);
    const UP: Act = button(LEFT, false);

    /// Fingers at places, a number of milliseconds after the start; what is
    /// due by the last of them is done, too.
    fn acts(events: &[(u64, i32, Phase, Point)], until: u64) -> Vec<Act> {
        let (mut gestures, start) = (Gestures::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        let mut acts = Vec::new();
        for (ms, finger, phase, place) in events {
            while let Some(next) = gestures.next().filter(|n| *n < at(*ms)) {
                acts.extend(gestures.tick(next));
            }
            acts.extend(gestures.touch(*finger, *phase, *place, at(*ms)));
        }
        while let Some(next) = gestures.next().filter(|n| *n <= at(until)) {
            acts.extend(gestures.tick(next));
        }
        acts
    }

    #[test]
    fn a_finger_moves_the_cursor_and_presses_nothing() {
        let events = [(0, 0, Phase::Down, (10.0, 10.0)), (10, 0, Phase::Moved, (12.0, 10.0)), (20, 0, Phase::Moved, (40.0, 10.0)), (30, 0, Phase::Moved, (45.0, 20.0)), (400, 0, Phase::Up, (45.0, 20.0))];
        assert_eq!(acts(&events, 2000), [Act::Move((30.0, 0.0)), Act::Move((5.0, 10.0))]);
    }

    #[test]
    fn a_cursor_can_be_thrown_and_caught() {
        let (mut gestures, start) = (Gestures::default(), Instant::now());
        let at = |ms| start + Duration::from_millis(ms);
        gestures.touch(0, Phase::Down, (0.0, 0.0), at(0));
        for i in 1..=5 {
            gestures.touch(0, Phase::Moved, (i as f32 * 16.0, 0.0), at(i * 8));
        }
        gestures.touch(0, Phase::Up, (80.0, 0.0), at(40));
        let (mut far, mut last) = (0.0, f32::MAX);
        let mut end = at(40);
        while let Some(next) = gestures.next() {
            let [Act::Move((x, _))] = gestures.tick(next)[..] else { panic!("only moves") };
            assert!(x > 0.0 && x < last, "slower and slower");
            (far, last, end) = (far + x, x, next);
        }
        assert!((150.0..250.0).contains(&far) && end < at(1500), "{far}");

        gestures.touch(0, Phase::Down, (0.0, 0.0), at(2000));
        gestures.touch(0, Phase::Moved, (90.0, 0.0), at(2010));
        gestures.touch(0, Phase::Up, (90.0, 0.0), at(2015));
        assert!(gestures.next().is_some());
        gestures.touch(0, Phase::Down, (90.0, 0.0), at(2020));
        gestures.touch(0, Phase::Up, (90.0, 0.0), at(2700));
        assert_eq!(gestures.next(), None, "a touch stops it");
    }

    #[test]
    fn a_tap_clicks_and_two_click_twice() {
        let tap = [(0, 0, Phase::Down, (10.0, 10.0)), (80, 0, Phase::Up, (11.0, 10.0))];
        assert_eq!(acts(&tap, 2000), [DOWN, UP]);
        let twice = [tap[0], tap[1], (200, 0, Phase::Down, (10.0, 10.0)), (260, 0, Phase::Up, (10.0, 10.0))];
        assert_eq!(acts(&twice, 2000), [DOWN, UP, DOWN, UP]);
    }

    #[test]
    fn a_tap_and_then_a_moving_finger_drag() {
        let events = [(0, 0, Phase::Down, (10.0, 10.0)), (80, 0, Phase::Up, (10.0, 10.0)), (200, 0, Phase::Down, (10.0, 10.0)), (900, 0, Phase::Moved, (60.0, 10.0)), (2000, 0, Phase::Up, (60.0, 10.0))];
        assert_eq!(acts(&events, 3000), [DOWN, Act::Move((50.0, 0.0)), UP]);
    }

    #[test]
    fn holding_still_buzzes_and_clicks_right() {
        let events = [(0, 0, Phase::Down, (10.0, 10.0)), (1200, 0, Phase::Up, (12.0, 10.0))];
        assert_eq!(acts(&events, 2000), [Act::Buzz, button(RIGHT, true), button(RIGHT, false)]);
        let between = [events[0], (700, 0, Phase::Up, (10.0, 10.0))];
        assert_eq!(acts(&between, 2000), []);
    }

    #[test]
    fn two_fingers_side_by_side_scroll() {
        let events = [(0, 0, Phase::Down, (100.0, 100.0)), (10, 1, Phase::Down, (150.0, 100.0)), (20, 0, Phase::Moved, (100.0, 110.0)), (20, 1, Phase::Moved, (150.0, 110.0)), (90, 1, Phase::Up, (150.0, 110.0)), (95, 0, Phase::Moved, (200.0, 200.0)), (99, 0, Phase::Up, (200.0, 200.0))];
        assert_eq!(acts(&events, 2000), [Act::Scroll(60), Act::Scroll(60)], "and the one that stays does nothing");
    }

    #[test]
    fn two_fingers_apart_zoom() {
        let events = [(0, 3, Phase::Down, (100.0, 100.0)), (10, 5, Phase::Down, (300.0, 100.0)), (20, 5, Phase::Moved, (500.0, 100.0))];
        assert_eq!(acts(&events, 2000), [Act::Zoom { by: 2.0, from: (200.0, 100.0), to: (300.0, 100.0) }]);
    }

    #[test]
    fn a_finger_can_be_the_mouse_itself_and_two_still_zoom() {
        use crate::session::touch::Act as Mouse;
        let (mut gestures, now) = (Gestures::default(), Instant::now());
        gestures.set_there(true);
        let there = |act, at| Act::There(Step { act, at });
        assert_eq!(gestures.touch(0, Phase::Down, (10.0, 10.0), now), [there(Mouse::Move, (10.0, 10.0))]);
        assert_eq!(gestures.touch(0, Phase::Moved, (90.0, 10.0), now), [there(Mouse::Press(LEFT), (10.0, 10.0)), there(Mouse::Move, (90.0, 10.0))]);
        assert_eq!(gestures.touch(1, Phase::Down, (290.0, 10.0), now), [there(Mouse::Release(LEFT), (90.0, 10.0))]);
        assert_eq!(gestures.touch(1, Phase::Moved, (490.0, 10.0), now), [Act::Zoom { by: 2.0, from: (190.0, 10.0), to: (290.0, 10.0) }]);
        gestures.touch(1, Phase::Up, (490.0, 10.0), now);
        gestures.touch(0, Phase::Up, (90.0, 10.0), now);
        gestures.touch(0, Phase::Down, (10.0, 10.0), now);
        assert_eq!(gestures.touch(0, Phase::Up, (10.0, 10.0), now), [there(Mouse::Press(LEFT), (10.0, 10.0)), there(Mouse::Release(LEFT), (10.0, 10.0))]);
    }

    #[test]
    fn nothing_stays_pressed() {
        let tap = [(0, 0, Phase::Down, (10.0, 10.0)), (80, 0, Phase::Up, (10.0, 10.0)), (200, 0, Phase::Down, (10.0, 10.0))];
        assert_eq!(acts(&[tap[0], tap[1], tap[2], (250, 1, Phase::Down, (50.0, 10.0))], 2000), [DOWN, UP]);
        assert_eq!(acts(&[tap[0], tap[1], tap[2], (250, 0, Phase::Lost, (10.0, 10.0))], 2000), [DOWN, UP]);
        let mut gestures = Gestures::default();
        for (_, finger, phase, at) in tap {
            gestures.touch(finger, phase, at, Instant::now());
        }
        assert_eq!((gestures.stop(), gestures.next()), (vec![UP], None));
    }
}
