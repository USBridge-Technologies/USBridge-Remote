//! The game controls of the stream: touches go in, input goes to the host.

use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};

use tokio::sync::Notify;
use usbridge_core::game::{Act, Engine, Layout, Mark, Phase};
use usbridge_rt::Instant;
use usbridge_stream::{input::MouseEvent, pads::Shape, video::Input};

use super::{media::Media, pads};
use crate::app::{App, lock};

/// Where the controls are in the window, in physical pixels, and how many of
/// these a logical one has.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

pub struct Controls {
    app: Weak<App>,
    engine: Mutex<Engine>,
    place: Mutex<Place>,
    /// Something waits for what is due later.
    waits: AtomicBool,
    touched: Notify,
}

impl Controls {
    pub fn new(app: Weak<App>) -> Self {
        Self { app, engine: Mutex::default(), place: Mutex::default(), waits: AtomicBool::new(false), touched: Notify::new() }
    }

    pub fn set_layout(&self, layout: Layout) {
        let mut engine = lock(&self.engine);
        let acts = engine.set_layout(layout);
        self.perform(&acts);
    }

    /// `size` is in logical pixels.
    pub fn arrange(&self, place: Place, size: (f32, f32)) {
        lock(&self.engine).set_area(size.0, size.1);
        *lock(&self.place) = place;
    }

    /// Lets go of everything.
    pub fn release(&self) {
        let mut engine = lock(&self.engine);
        let acts = engine.release();
        self.perform(&acts);
    }

    pub fn marks(&self) -> Vec<Mark> {
        lock(&self.engine).marks()
    }

    /// Comes from any thread; `at` is in logical pixels of the area.
    pub fn touch(self: &Arc<Self>, finger: i32, phase: Phase, at: (f32, f32)) {
        let mut engine = lock(&self.engine);
        // Sent under the lock, so that touches and timers keep their order.
        let acts = engine.touch(finger, phase, at, Instant::now());
        self.perform(&acts);
        if engine.next().is_some() {
            if self.waits.swap(true, Ordering::Relaxed) {
                self.touched.notify_one();
            } else if let Some(app) = self.app.upgrade() {
                app.runtime.spawn(self.clone().keep_time());
            }
        }
    }

    async fn keep_time(self: Arc<Self>) {
        loop {
            let next = {
                let mut engine = lock(&self.engine);
                let acts = engine.tick(Instant::now());
                self.perform(&acts);
                let next = engine.next();
                // Under the lock, so that no touch counts on it any more.
                if next.is_none() {
                    self.waits.store(false, Ordering::Relaxed);
                }
                next
            };
            let Some(next) = next else { return };
            tokio::select! {
                () = usbridge_rt::sleep_until(next) => {}
                () = self.touched.notified() => {}
            }
        }
    }

    fn perform(&self, acts: &[Act]) {
        let Some(app) = self.app.upgrade().filter(|_| !acts.is_empty()) else { return };
        let media = app.remote.media();
        let place = *lock(&self.place);
        for act in acts {
            match (*act, media.as_deref()) {
                (Act::Menu, _) => app.on_ui(crate::pages::game::open_menu),
                (act, Some(media)) => send(media, act, place),
                (_, None) => {}
            }
        }
    }
}

fn send(media: &Media, act: Act, place: Place) {
    match act {
        Act::Key { key, pressed } => media.press(key, pressed),
        Act::Button { button, pressed } => media.captured(MouseEvent::Button { button: button.into(), pressed }),
        Act::Wheel(clicks) => media.captured(MouseEvent::Scrolled { vertical: clicks, horizontal: 0 }),
        Act::Move { dx, dy } => media.captured(MouseEvent::Moved { dx, dy }),
        Act::Place { x, y } => {
            let whole = |start: f32, v: f32| (start + v * place.scale).round() as i32;
            media.touch(Input::Moved { x: whole(place.x, x), y: whole(place.y, y) });
        }
        Act::Pad(pad) => media.pad(pads::TOUCH, Shape::Xbox, pad),
        Act::Menu => {}
    }
}
