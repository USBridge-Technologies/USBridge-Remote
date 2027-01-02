//! The picture as a touchpad: fingers move a cursor of our own over it.

mod gestures;

use std::sync::{Arc, Mutex, Weak};

use usbridge_core::game::Phase;
use usbridge_rt::Instant;

use crate::{app::{App, lock}, platform};
use gestures::{Act, Gestures};

pub struct Touchpad {
    app: Weak<App>,
    gestures: Mutex<Gestures>,
}

impl Touchpad {
    pub fn new(app: Weak<App>) -> Self {
        Self { app, gestures: Mutex::default() }
    }

    /// Comes from any thread; `at` is in logical pixels of the picture's room.
    pub fn touch(self: &Arc<Self>, finger: i32, phase: Phase, at: (f32, f32)) {
        let there = self.app.upgrade().filter(|_| phase == Phase::Down).map(|app| !app.settings().touch_cursor);
        self.act(|gestures| {
            if let Some(there) = there {
                gestures.set_there(there);
            }
            gestures.touch(finger, phase, at, Instant::now())
        });
    }

    /// Lets go of everything.
    pub fn release(self: &Arc<Self>) {
        self.act(Gestures::stop);
    }

    fn act(self: &Arc<Self>, what: impl FnOnce(&mut Gestures) -> Vec<Act>) {
        let mut gestures = lock(&self.gestures);
        let before = gestures.next();
        let acts = what(&mut gestures);
        // Under the lock, so that touches and what comes later keep their order.
        self.perform(&acts);
        let next = gestures.next();
        if let Some(next) = next.filter(|_| next != before) {
            self.tick_at(next);
        }
    }

    fn tick_at(self: &Arc<Self>, when: Instant) {
        let Some(app) = self.app.upgrade() else { return };
        let this = self.clone();
        app.runtime.spawn(async move {
            usbridge_rt::sleep_until(when).await;
            this.act(|gestures| gestures.tick(Instant::now()));
        });
    }

    fn perform(&self, acts: &[Act]) {
        let Some(media) = self.app.upgrade().filter(|_| !acts.is_empty()).and_then(|app| app.remote.media()) else { return };
        for act in acts {
            match *act {
                Act::Move(by) => media.move_cursor(by),
                Act::Button { button, pressed } => media.press_cursor(button, pressed),
                Act::Scroll(up) => media.wheel(up, 0),
                Act::Zoom { by, from, to } => media.zoom(by, from, to),
                Act::There(step) => media.touch_at(step),
                Act::Buzz => platform::buzz(),
            }
        }
    }
}
