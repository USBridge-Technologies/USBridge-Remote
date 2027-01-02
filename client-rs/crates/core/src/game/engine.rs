//! What fingers on the controls do.

use std::{collections::{BTreeMap, VecDeque}, time::Duration};

use usbridge_rt::Instant;

use super::{Control, FreeMode, Kind, Layout, Mode, PAD_BUTTONS, Shape, keys::{self, Input}};

const DOUBLE_TAP: Duration = Duration::from_millis(300);
const LONG_PRESS: Duration = Duration::from_millis(500);
/// Longer than this is no tap where dragging looks around.
const TAP: Duration = Duration::from_millis(250);
/// How far a finger may slip and still tap.
const SLIP: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Down,
    Moved,
    Up,
    /// The system took the finger over.
    Lost,
}

/// The whole state of a gamepad, as Limelight.h has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pad {
    pub buttons: u32,
    pub triggers: [u8; 2],
    /// Right and up are positive.
    pub left: [i16; 2],
    pub right: [i16; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Key { key: u8, pressed: bool },
    Button { button: u8, pressed: bool },
    Wheel(i32),
    Move { dx: i32, dy: i32 },
    /// Puts the pointer to a place in the area.
    Place { x: f32, y: f32 },
    Pad(Pad),
    Menu,
}

/// How a control is to be drawn now.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mark {
    pub lit: bool,
    /// The knob of a stick, from its middle.
    pub knob: (f32, f32),
    /// The stick, from its own place.
    pub base: (f32, f32),
}

struct Finger {
    /// The control it came down on.
    on: Option<usize>,
    from: (f32, f32),
    last: (f32, f32),
    since: Instant,
    moved: bool,
    /// The middle of the stick it holds.
    middle: (f32, f32),
    /// Of a stick made of keys: a bit for each, and the one at the edge.
    held: [bool; 4],
    outer: bool,
    /// Movement of the mouse that is not a whole step yet.
    rest: (f32, f32),
    /// It moves the pointer: only one does.
    points: bool,
    /// When it has been still for long.
    long: Option<Instant>,
    clicked: bool,
    drags: Option<u8>,
}

#[derive(Default)]
struct State {
    fingers: u32,
    latched: bool,
    /// The finger that unlatched it does nothing when it leaves.
    ignored: u32,
    last_down: Option<Instant>,
    /// Inputs still to come, and when the next one does.
    queue: VecDeque<(Input, bool)>,
    due: Option<Instant>,
    turbo: Option<Instant>,
}

/// Turns touches into input for one layout. Places and sizes are logical
/// pixels of the area the controls are in.
pub struct Engine {
    layout: Layout,
    area: (f32, f32),
    fingers: BTreeMap<i32, Finger>,
    states: Vec<State>,
    /// How many controls hold an input, so that they do not fight.
    keys: BTreeMap<u8, u32>,
    buttons: BTreeMap<u8, u32>,
    pad: Pad,
    sent: Pad,
    acts: Vec<Act>,
}

fn inputs(names: &[String]) -> Vec<Input> {
    names.iter().filter_map(|name| keys::parse(name)).collect()
}

/// Whether up, left, down and right are held. `y` points down.
fn directions(x: f32, y: f32, diagonals: bool) -> [bool; 4] {
    // From the right, against the clock.
    let angle = (-y).atan2(x).to_degrees().rem_euclid(360.0);
    if diagonals {
        let sector = ((angle + 22.5) / 45.0) as usize % 8;
        [matches!(sector, 1..=3), matches!(sector, 3..=5), matches!(sector, 5..=7), matches!(sector, 0 | 1 | 7)]
    } else {
        let sector = ((angle + 45.0) / 90.0) as usize % 4;
        [sector == 1, sector == 2, sector == 3, sector == 0]
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new(Layout::default())
    }
}

impl Engine {
    pub fn new(layout: Layout) -> Self {
        let states = layout.controls.iter().map(|_| State::default()).collect();
        Self { layout, area: (0.0, 0.0), fingers: BTreeMap::new(), states, keys: BTreeMap::new(), buttons: BTreeMap::new(), pad: Pad::default(), sent: Pad::default(), acts: Vec::new() }
    }

    /// Also lets go of what is held.
    pub fn set_layout(&mut self, layout: Layout) -> Vec<Act> {
        let acts = self.release();
        self.states = layout.controls.iter().map(|_| State::default()).collect();
        self.layout = layout;
        acts
    }

    pub fn set_area(&mut self, width: f32, height: f32) {
        self.area = (width, height);
    }

    pub fn release(&mut self) -> Vec<Act> {
        self.fingers.clear();
        for state in &mut self.states {
            *state = State::default();
        }
        for key in std::mem::take(&mut self.keys).into_keys() {
            self.acts.push(Act::Key { key, pressed: false });
        }
        for button in std::mem::take(&mut self.buttons).into_keys() {
            self.acts.push(Act::Button { button, pressed: false });
        }
        self.pad = Pad::default();
        self.tell_pad();
        std::mem::take(&mut self.acts)
    }

    /// When `tick` has something to do.
    pub fn next(&self) -> Option<Instant> {
        self.states.iter().flat_map(|s| [s.due, s.turbo]).chain(self.fingers.values().map(|f| f.long)).flatten().min()
    }

    pub fn tick(&mut self, now: Instant) -> Vec<Act> {
        let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        for i in 0..self.states.len() {
            if is_due(self.states[i].due) {
                self.step(i, now);
            }
            if is_due(self.states[i].turbo) {
                self.repeat(i, now);
            }
        }
        let still: Vec<_> = self.fingers.iter().filter(|(_, f)| is_due(f.long)).map(|(id, _)| *id).collect();
        for id in still {
            if let Some(finger) = self.fingers.get_mut(&id) {
                finger.long = None;
                finger.clicked = true;
                self.click(3);
            }
        }
        std::mem::take(&mut self.acts)
    }

    /// One mark for every control of the layout.
    pub fn marks(&self) -> Vec<Mark> {
        let mut marks: Vec<_> = self.states.iter().map(|s| Mark { lit: s.latched && !self.layout.quiet, ..Mark::default() }).collect();
        for finger in self.fingers.values() {
            let Some(i) = finger.on else { continue };
            let control = &self.layout.controls[i];
            marks[i].lit = !self.layout.quiet;
            if control.shape() == Shape::Stick {
                let (middle, radius) = (control.middle(self.area), control.size / 2.0);
                let (x, y, _) = pushed(finger, control, finger.last);
                marks[i].knob = (x * radius, y * radius);
                marks[i].base = (finger.middle.0 - middle.0, finger.middle.1 - middle.1);
            }
        }
        marks
    }

    /// The control at a place: the last one drawn is on top.
    fn hit(&self, at: (f32, f32)) -> Option<usize> {
        self.layout.controls.iter().rposition(|control| {
            let (middle, (width, height)) = (control.middle(self.area), control.extent());
            let (dx, dy) = (at.0 - middle.0, at.1 - middle.1);
            match control.shape() {
                // A thumb seldom lands in the middle.
                Shape::Stick => dx.hypot(dy) <= width / 2.0 * 1.4,
                Shape::Round => dx.hypot(dy) <= width / 2.0 * 1.15,
                Shape::Area => dx.abs() <= width / 2.0 && dy.abs() <= height / 2.0,
                Shape::Pill | Shape::Square => dx.abs() <= width / 2.0 * 1.15 && dy.abs() <= height / 2.0 * 1.15,
            }
        })
    }

    pub fn touch(&mut self, id: i32, phase: Phase, at: (f32, f32), now: Instant) -> Vec<Act> {
        match phase {
            Phase::Down => {
                if let Some(old) = self.fingers.remove(&id) {
                    self.leave(old, true, now);
                }
                self.land(id, at, now);
            }
            Phase::Moved => self.slide(id, at),
            Phase::Up | Phase::Lost => {
                // A finger that the system takes is reported at any place.
                if phase == Phase::Up {
                    self.slide(id, at);
                }
                if let Some(finger) = self.fingers.remove(&id) {
                    self.leave(finger, phase == Phase::Lost, now);
                }
            }
        }
        std::mem::take(&mut self.acts)
    }

    fn land(&mut self, id: i32, at: (f32, f32), now: Instant) {
        let on = self.hit(at);
        let mut finger = Finger {
            on, from: at, last: at, since: now, moved: false, middle: at, held: [false; 4], outer: false, rest: (0.0, 0.0), points: false, long: None, clicked: false, drags: None,
        };
        let Some(i) = on else {
            let mode = self.layout.free.mode;
            if matches!(mode, FreeMode::Pointer | FreeMode::Camera) && !self.fingers.values().any(|f| f.points) {
                finger.points = true;
                finger.long = (mode == FreeMode::Pointer).then(|| now + LONG_PRESS);
                self.acts.push(Act::Place { x: at.0, y: at.1 });
            }
            self.fingers.insert(id, finger);
            return;
        };
        let control = self.layout.controls[i].clone();
        if !control.floating {
            finger.middle = control.middle(self.area);
        }
        match control.kind {
            Kind::Button => self.press(i, &control, now),
            Kind::Joystick | Kind::PadStick => self.push(&mut finger, &control, at),
            Kind::Lookpad => self.hold_name(&control.hold_bind, true),
            Kind::PadButton | Kind::Menu | Kind::Unknown => {}
        }
        self.fingers.insert(id, finger);
        self.gather_pad();
    }

    fn slide(&mut self, id: i32, at: (f32, f32)) {
        let Some(mut finger) = self.fingers.remove(&id) else { return };
        let (dx, dy) = (at.0 - finger.last.0, at.1 - finger.last.1);
        finger.last = at;
        let free = self.layout.free.clone();
        if !finger.moved && (at.0 - finger.from.0).hypot(at.1 - finger.from.1) > SLIP {
            finger.moved = true;
            finger.long = None;
            if finger.points && !finger.clicked {
                let button = if free.mode == FreeMode::Camera { 3 } else { 1 };
                finger.drags = Some(button);
                self.hold(Input::Button(button), true);
            }
        }
        match finger.on.map(|i| self.layout.controls[i].clone()) {
            Some(control) => match control.kind {
                Kind::Joystick | Kind::PadStick => self.push(&mut finger, &control, at),
                Kind::Lookpad => self.look(&mut finger, (dx, dy), control.sens),
                Kind::Button if control.look => self.look(&mut finger, (dx, dy), control.sens),
                _ => {}
            },
            None => match free.mode {
                FreeMode::Pointer if finger.points && finger.moved => self.acts.push(Act::Place { x: at.0, y: at.1 }),
                FreeMode::Camera if finger.points && finger.moved => self.look(&mut finger, (dx, dy), free.sens),
                FreeMode::Look => self.look(&mut finger, (dx, dy), free.sens),
                _ => {}
            },
        }
        self.fingers.insert(id, finger);
    }

    fn leave(&mut self, mut finger: Finger, lost: bool, now: Instant) {
        let Some(i) = finger.on else {
            if let Some(button) = finger.drags {
                self.hold(Input::Button(button), false);
            } else if !(lost || finger.moved || finger.clicked) {
                let taps = finger.points || self.layout.free.mode == FreeMode::Look && now - finger.since < TAP;
                if taps {
                    self.click(1);
                }
            }
            return;
        };
        let control = self.layout.controls[i].clone();
        match control.kind {
            Kind::Button => self.lift(i, &control, now),
            Kind::Joystick => self.direct(&mut finger, &control, [false; 4], false),
            Kind::PadStick => self.tilt(&control, 0.0, 0.0),
            Kind::Lookpad => self.hold_name(&control.hold_bind, false),
            Kind::Menu if !lost => self.acts.push(Act::Menu),
            Kind::PadButton | Kind::Menu | Kind::Unknown => {}
        }
        self.gather_pad();
    }

    fn hold(&mut self, input: Input, pressed: bool) {
        let (held, number, act): (_, _, fn(u8, bool) -> Act) = match input {
            Input::Key(key) => (&mut self.keys, key, |key, pressed| Act::Key { key, pressed }),
            Input::Button(button) => (&mut self.buttons, button, |button, pressed| Act::Button { button, pressed }),
            Input::Wheel(clicks) => {
                if pressed {
                    self.acts.push(Act::Wheel(clicks));
                }
                return;
            }
        };
        let count = held.entry(number).or_default();
        if pressed {
            *count += 1;
            if *count == 1 {
                self.acts.push(act(number, true));
            }
        } else if *count <= 1 {
            // None at all if it was let go of with everything else.
            if held.remove(&number) == Some(1) {
                self.acts.push(act(number, false));
            }
        } else {
            *count -= 1;
        }
    }

    fn hold_name(&mut self, name: &str, pressed: bool) {
        if let Some(input) = keys::parse(name) {
            self.hold(input, pressed);
        }
    }

    fn click(&mut self, button: u8) {
        self.hold(Input::Button(button), true);
        self.hold(Input::Button(button), false);
    }

    fn look(&mut self, finger: &mut Finger, (dx, dy): (f32, f32), sens: f32) {
        let (x, y) = (finger.rest.0 + dx * sens, finger.rest.1 + dy * sens);
        finger.rest = (x.fract(), y.fract());
        let (dx, dy) = (x as i32, y as i32);
        if (dx, dy) != (0, 0) {
            self.acts.push(Act::Move { dx, dy });
        }
    }

    /// Several inputs go one after the other, and stay in order when a
    /// finger is quicker than they are.
    fn enqueue(&mut self, i: usize, steps: impl IntoIterator<Item = (Input, bool)>, spaced: bool, now: Instant) {
        let state = &mut self.states[i];
        let idle = state.due.is_none();
        state.queue.extend(steps);
        if !idle {
            return;
        }
        if spaced {
            self.step(i, now);
        } else {
            while let Some((input, pressed)) = self.states[i].queue.pop_front() {
                self.hold(input, pressed);
            }
        }
    }

    fn step(&mut self, i: usize, now: Instant) {
        if let Some((input, pressed)) = self.states[i].queue.pop_front() {
            self.hold(input, pressed);
        }
        let state = &mut self.states[i];
        state.due = (!state.queue.is_empty()).then(|| now + Duration::from_millis(self.layout.gap_ms.into()));
    }

    fn tap(&mut self, i: usize, now: Instant) {
        let inputs = inputs(&self.layout.controls[i].bind);
        let (down, up) = (inputs.clone().into_iter().map(|k| (k, true)), inputs.into_iter().rev().map(|k| (k, false)));
        self.enqueue(i, down.chain(up), true, now);
    }

    fn repeat(&mut self, i: usize, now: Instant) {
        // Slower than told if it cannot keep up.
        if self.states[i].queue.is_empty() {
            self.tap(i, now);
        }
        self.states[i].turbo = Some(now + Duration::from_millis(self.layout.controls[i].rate_ms.max(1).into()));
    }

    fn activate(&mut self, i: usize, control: &Control, on: bool, now: Instant) {
        if control.mode == Mode::Turbo {
            if on { self.repeat(i, now) } else { self.states[i].turbo = None }
            return;
        }
        let mut inputs = inputs(&control.bind);
        if !on {
            inputs.reverse();
        }
        let spaced = inputs.len() > 1;
        self.enqueue(i, inputs.into_iter().map(|k| (k, on)), spaced, now);
    }

    fn press(&mut self, i: usize, control: &Control, now: Instant) {
        let state = &mut self.states[i];
        match control.mode {
            Mode::Tap => self.tap(i, now),
            Mode::Toggle => {
                state.latched = !state.latched;
                let on = state.latched;
                self.activate(i, control, on, now);
            }
            _ if state.latched => {
                state.latched = false;
                state.ignored += 1;
                self.activate(i, control, false, now);
            }
            _ => {
                let twice = control.lock2tap && state.last_down.is_some_and(|last| now - last < DOUBLE_TAP);
                state.last_down = (!twice).then_some(now);
                state.latched = twice;
                state.fingers += 1;
                if state.fingers == 1 {
                    self.activate(i, control, true, now);
                }
            }
        }
    }

    fn lift(&mut self, i: usize, control: &Control, now: Instant) {
        if matches!(control.mode, Mode::Tap | Mode::Toggle) {
            return;
        }
        let state = &mut self.states[i];
        if state.ignored > 0 {
            state.ignored -= 1;
            return;
        }
        state.fingers = state.fingers.saturating_sub(1);
        if state.fingers == 0 && !state.latched {
            self.activate(i, control, false, now);
        }
    }

    fn push(&mut self, finger: &mut Finger, control: &Control, at: (f32, f32)) {
        let (x, y, far) = pushed(finger, control, at);
        if control.kind == Kind::PadStick {
            // From nothing at the edge of the dead zone to all of it.
            let part = if far <= control.dead { 0.0 } else { (far - control.dead) / (1.0 - control.dead) / far };
            return self.tilt(control, x * part, -y * part);
        }
        let held = if far < control.dead { [false; 4] } else { directions(x, y, control.diag) };
        let outer = far >= control.outer_at && held.contains(&true);
        self.direct(finger, control, held, outer);
    }

    fn direct(&mut self, finger: &mut Finger, control: &Control, held: [bool; 4], outer: bool) {
        // What is let go of first, so that opposite keys are never both held.
        for pressed in [false, true] {
            for ((name, was), is) in control.keys.iter().zip(finger.held).zip(held) {
                if was != is && is == pressed {
                    self.hold_name(name, pressed);
                }
            }
            if finger.outer != outer && outer == pressed {
                self.hold_name(&control.outer, pressed);
            }
        }
        (finger.held, finger.outer) = (held, outer);
    }

    fn tilt(&mut self, control: &Control, x: f32, y: f32) {
        let axis = |v: f32| (v.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16;
        let stick = if control.stick == "R" { &mut self.pad.right } else { &mut self.pad.left };
        *stick = [axis(x), axis(y)];
        self.tell_pad();
    }

    fn gather_pad(&mut self) {
        let held = |name: &str| self.fingers.values().filter_map(|f| f.on).any(|i| self.layout.controls[i].kind == Kind::PadButton && self.layout.controls[i].pad == name);
        self.pad.buttons = PAD_BUTTONS.iter().filter(|(name, _)| held(name)).fold(0, |all, (_, flag)| all | flag);
        self.pad.triggers = ["LT", "RT"].map(|name| if held(name) { u8::MAX } else { 0 });
        self.tell_pad();
    }

    fn tell_pad(&mut self) {
        if self.pad != self.sent {
            self.sent = self.pad;
            self.acts.push(Act::Pad(self.pad));
        }
    }
}

/// How far a stick is pushed, as shares of its radius, and in all.
fn pushed(finger: &Finger, control: &Control, at: (f32, f32)) -> (f32, f32, f32) {
    let radius = (control.size / 2.0).max(1.0);
    let (x, y) = ((at.0 - finger.middle.0) / radius, (at.1 - finger.middle.1) / radius);
    let far = x.hypot(y);
    if far > 1.0 { (x / far, y / far, 1.0) } else { (x, y, far) }
}

#[cfg(test)]
mod tests {
    use super::{super::Free, *};

    struct Rig {
        engine: Engine,
        start: Instant,
        ms: u64,
    }

    impl Rig {
        fn new(controls: Vec<Control>, free: FreeMode) -> Self {
            let mut layout = Layout { controls, free: Free { mode: free, sens: 1.0 }, ..Layout::default() };
            layout.mend();
            let mut engine = Engine::new(layout);
            engine.set_area(1000.0, 500.0);
            Self { engine, start: Instant::now(), ms: 0 }
        }

        fn now(&self) -> Instant {
            self.start + Duration::from_millis(self.ms)
        }

        fn touch(&mut self, id: i32, phase: Phase, x: f32, y: f32) -> String {
            let now = self.now();
            told(self.engine.touch(id, phase, (x, y), now))
        }

        fn tap(&mut self, x: f32, y: f32) -> String {
            let down = self.touch(1, Phase::Down, x, y);
            [down, self.touch(1, Phase::Up, x, y)].join(" ").trim().to_owned()
        }

        /// Time passes, with everything that is due done on time.
        fn wait(&mut self, ms: u64) -> String {
            let end = self.start + Duration::from_millis(self.ms + ms);
            let mut acts = Vec::new();
            while let Some(at) = self.engine.next().filter(|at| *at <= end) {
                acts.extend(self.engine.tick(at));
            }
            self.ms += ms;
            told(acts)
        }
    }

    fn told(acts: Vec<Act>) -> String {
        let sign = |pressed| if pressed { '+' } else { '-' };
        let name = |key: u8| match key {
            0xA0 => "Shift".into(),
            0xA2 => "Ctrl".into(),
            key => char::from(key).to_string(),
        };
        acts.into_iter().map(|act| match act {
            Act::Key { key, pressed } => format!("{}{}", sign(pressed), name(key)),
            Act::Button { button, pressed } => format!("{}mouse{button}", sign(pressed)),
            Act::Wheel(clicks) => format!("wheel{clicks}"),
            Act::Move { dx, dy } => format!("move{dx},{dy}"),
            Act::Place { x, y } => format!("at{x},{y}"),
            Act::Pad(pad) => format!("pad{:x}/{:?}{:?}{:?}", pad.buttons, pad.triggers, pad.left, pad.right),
            Act::Menu => "menu".into(),
        }).collect::<Vec<_>>().join(" ")
    }

    fn button(bind: &[&str], mode: Mode) -> Control {
        Control { size: 60.0, bind: bind.iter().map(|b| (*b).into()).collect(), mode, ..Control::new(Kind::Button) }
    }

    fn one(control: Control) -> Rig {
        Rig::new(vec![control], FreeMode::Nothing)
    }

    #[test]
    fn a_button_follows_the_finger() {
        let mut rig = one(button(&["Q"], Mode::Hold));
        assert_eq!(rig.touch(1, Phase::Down, 500.0, 250.0), "+Q");
        assert!(rig.engine.marks()[0].lit);
        rig.engine.layout.quiet = true;
        assert!(!rig.engine.marks()[0].lit, "not for who is distracted by it");
        assert_eq!(rig.touch(1, Phase::Moved, 700.0, 250.0), "", "wherever it goes");
        assert_eq!(rig.touch(1, Phase::Lost, 0.0, 0.0), "-Q");
        assert_eq!(rig.touch(1, Phase::Up, 0.0, 0.0), "");
        assert_eq!(rig.tap(100.0, 100.0), "", "beside it");
    }

    #[test]
    fn keys_together_go_one_by_one() {
        let mut rig = one(button(&["CTRL", "G"], Mode::Tap));
        assert_eq!(rig.touch(1, Phase::Down, 500.0, 250.0), "+Ctrl");
        assert_eq!(rig.wait(29), "");
        assert_eq!(rig.wait(1), "+G");
        assert_eq!(rig.wait(100), "-G -Ctrl");
        let mut rig = one(button(&["CTRL", "G"], Mode::Hold));
        assert_eq!(rig.tap(500.0, 250.0), "+Ctrl");
        assert_eq!(rig.wait(1000), "+G -G -Ctrl", "in order, though the finger was quicker");
    }

    #[test]
    fn a_switch_stays_until_the_next_tap() {
        let mut rig = one(button(&["RMB"], Mode::Toggle));
        assert_eq!(rig.tap(500.0, 250.0), "+mouse3");
        assert!(rig.engine.marks()[0].lit);
        assert_eq!(rig.tap(500.0, 250.0), "-mouse3");
        assert!(!rig.engine.marks()[0].lit);
    }

    #[test]
    fn two_taps_lock() {
        let mut rig = one(Control { lock2tap: true, ..button(&["Q"], Mode::Hold) });
        assert_eq!(rig.tap(500.0, 250.0), "+Q -Q");
        rig.wait(100);
        assert_eq!(rig.tap(500.0, 250.0), "+Q");
        assert_eq!(rig.wait(5000), "");
        assert_eq!(rig.tap(500.0, 250.0), "-Q");
        rig.wait(1000);
        assert_eq!(rig.tap(500.0, 250.0), "+Q -Q");
    }

    #[test]
    fn turbo_repeats_until_it_is_let_go() {
        let mut rig = one(button(&["Z"], Mode::Turbo));
        assert_eq!(rig.touch(1, Phase::Down, 500.0, 250.0), "+Z");
        assert_eq!(rig.wait(250), "-Z +Z -Z +Z -Z");
        assert_eq!(rig.touch(1, Phase::Up, 500.0, 250.0), "");
        assert_eq!(rig.wait(1000), "");
    }

    #[test]
    fn a_stick_presses_the_keys_of_its_direction() {
        // Its middle is at 100, 250; the radius is 50.
        let mut rig = one(Control { x: 0.1, size: 100.0, outer: "SHIFT".into(), ..Control::new(Kind::Joystick) });
        assert_eq!(rig.touch(1, Phase::Down, 100.0, 250.0), "");
        assert_eq!(rig.touch(1, Phase::Moved, 100.0, 215.0), "+W");
        assert_eq!(rig.touch(1, Phase::Moved, 125.0, 225.0), "+D");
        assert_eq!(rig.touch(1, Phase::Moved, 135.0, 250.0), "-W");
        assert_eq!(rig.touch(1, Phase::Moved, 60.0, 250.0), "-D +A", "never both");
        assert_eq!(rig.touch(1, Phase::Moved, 20.0, 250.0), "+Shift");
        assert_eq!(rig.engine.marks()[0].knob, (-50.0, 0.0));
        assert_eq!(rig.touch(1, Phase::Up, 20.0, 250.0), "-A -Shift");
        assert_eq!(rig.engine.marks()[0], Mark::default());
    }

    #[test]
    fn without_diagonals_one_key_is_held() {
        assert_eq!(directions(1.0, -0.9, false), [false, false, false, true]);
        assert_eq!(directions(1.0, -0.9, true), [true, false, false, true]);
        assert_eq!(directions(-1.0, 0.1, true), [false, true, false, false]);
        assert_eq!(directions(0.1, 1.0, false), [false, false, true, false]);
    }

    #[test]
    fn a_floating_stick_begins_where_the_finger_is() {
        let mut rig = one(Control { x: 0.1, size: 100.0, floating: true, ..Control::new(Kind::PadStick) });
        assert_eq!(rig.touch(1, Phase::Down, 120.0, 260.0), "");
        assert_eq!(rig.engine.marks()[0].base, (20.0, 10.0));
        assert_eq!(rig.touch(1, Phase::Moved, 120.0, 100.0), "pad0/[0, 0][0, 32767][0, 0]");
        assert_eq!(rig.touch(1, Phase::Up, 120.0, 100.0), "pad0/[0, 0][0, 0][0, 0]");
    }

    #[test]
    fn the_buttons_of_a_pad_are_held_together() {
        let pad = |name: &str, x| Control { pad: name.into(), x, ..Control::new(Kind::PadButton) };
        let mut rig = Rig::new(vec![pad("A", 0.2), pad("RT", 0.8)], FreeMode::Nothing);
        assert_eq!(rig.touch(1, Phase::Down, 200.0, 250.0), "pad1000/[0, 0][0, 0][0, 0]");
        assert_eq!(rig.touch(2, Phase::Down, 800.0, 250.0), "pad1000/[0, 255][0, 0][0, 0]");
        assert_eq!(rig.touch(1, Phase::Up, 200.0, 250.0), "pad0/[0, 255][0, 0][0, 0]");
        assert_eq!(told(rig.engine.release()), "pad0/[0, 0][0, 0][0, 0]");
        assert_eq!(rig.touch(2, Phase::Up, 800.0, 250.0), "", "forgotten");
    }

    #[test]
    fn two_buttons_share_a_key() {
        let at = |x| Control { x, ..button(&["SHIFT"], Mode::Hold) };
        let mut rig = Rig::new(vec![at(0.2), at(0.8)], FreeMode::Nothing);
        assert_eq!(rig.touch(1, Phase::Down, 200.0, 250.0), "+Shift");
        assert_eq!(rig.touch(2, Phase::Down, 800.0, 250.0), "");
        assert_eq!(rig.touch(1, Phase::Up, 200.0, 250.0), "");
        assert_eq!(rig.touch(2, Phase::Up, 800.0, 250.0), "-Shift");
    }

    #[test]
    fn everything_is_let_go_of_with_another_layout() {
        let mut rig = one(button(&["Q"], Mode::Toggle));
        rig.tap(500.0, 250.0);
        assert_eq!(told(rig.engine.set_layout(Layout::default())), "-Q");
        assert!(rig.engine.marks().is_empty() && rig.engine.next().is_none());
    }

    #[test]
    fn a_finger_beside_the_controls_is_a_mouse() {
        let mut rig = Rig::new(Vec::new(), FreeMode::Pointer);
        assert_eq!(rig.tap(100.0, 100.0), "at100,100 +mouse1 -mouse1");
        rig.touch(1, Phase::Down, 100.0, 100.0);
        assert_eq!(rig.wait(600), "+mouse3 -mouse3");
        assert_eq!(rig.touch(1, Phase::Up, 100.0, 100.0), "");
        rig.touch(1, Phase::Down, 100.0, 100.0);
        assert_eq!(rig.touch(2, Phase::Down, 300.0, 100.0), "", "there is one pointer");
        assert_eq!(rig.touch(1, Phase::Moved, 150.0, 100.0), "+mouse1 at150,100");
        assert_eq!(rig.touch(1, Phase::Up, 150.0, 100.0), "at150,100 -mouse1");
    }

    #[test]
    fn dragging_turns_the_camera() {
        let mut rig = Rig::new(Vec::new(), FreeMode::Camera);
        rig.touch(1, Phase::Down, 500.0, 250.0);
        assert_eq!(rig.touch(1, Phase::Moved, 530.0, 250.0), "+mouse3 move30,0");
        assert_eq!(rig.touch(1, Phase::Up, 530.0, 250.0), "-mouse3");
        let mut rig = Rig::new(Vec::new(), FreeMode::Look);
        assert_eq!(rig.tap(500.0, 250.0), "+mouse1 -mouse1");
        rig.touch(1, Phase::Down, 500.0, 250.0);
        assert_eq!(rig.touch(1, Phase::Moved, 500.6, 250.0), "");
        assert_eq!(rig.touch(1, Phase::Moved, 501.2, 250.0), "move1,0", "parts of a step add up");
    }

    #[test]
    fn an_area_moves_the_mouse_and_holds_a_button() {
        let mut rig = one(Control { hold_bind: "RMB".into(), sens: 2.0, ..Control::new(Kind::Lookpad) });
        assert_eq!(rig.touch(1, Phase::Down, 500.0, 250.0), "+mouse3");
        assert_eq!(rig.touch(1, Phase::Moved, 505.0, 245.0), "move10,-10");
        assert_eq!(rig.touch(1, Phase::Up, 505.0, 245.0), "-mouse3");
    }

    #[test]
    fn the_menu_opens_when_the_finger_leaves() {
        let mut rig = one(Control { size: 40.0, ..Control::new(Kind::Menu) });
        assert_eq!(rig.touch(1, Phase::Down, 500.0, 250.0), "");
        assert_eq!(rig.touch(1, Phase::Up, 500.0, 250.0), "menu");
        rig.touch(1, Phase::Down, 500.0, 250.0);
        assert_eq!(rig.touch(1, Phase::Lost, 500.0, 250.0), "");
    }
}
