//! Gamepads as the browser has them, which shows one once a button of it was
//! pressed on the page.

use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};

use js_sys::{Array, Object, Reflect};
use usbridge_rt::{AbortHandle, Instant, sleep, spawn};
use wasm_bindgen::{JsCast, JsValue, prelude::wasm_bindgen};
use web_sys::Gamepad;

use super::{Pad, REPEAT, State};

/// As often as browsers let a page wait.
const POLL: Duration = Duration::from_millis(4);
/// How long the motors run unless they are told again.
const RUMBLE_MS: u32 = 5000;

/// The flags of Limelight.h in the order of the browser's buttons. The
/// seventh and eighth are the triggers.
const BUTTONS: [u32; 17] = [0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0, 0, 0x0020, 0x0010, 0x0040, 0x0080, 0x0001, 0x0002, 0x0004, 0x0008, 0x0400];

#[wasm_bindgen]
extern "C" {
    type Motors;
    #[wasm_bindgen(method, js_name = playEffect)]
    fn play(this: &Motors, kind: &str, how: &Object) -> js_sys::Promise;
}

fn all() -> Vec<Gamepad> {
    let pads = web_sys::window().and_then(|w| w.navigator().get_gamepads().ok()).unwrap_or_else(Array::new);
    pads.iter().filter_map(|pad| pad.dyn_into::<Gamepad>().ok()).filter(Gamepad::connected).collect()
}

fn key(pad: &Gamepad) -> String {
    format!("{}#{}", pad.index(), pad.id())
}

fn find(id: &str) -> Option<Gamepad> {
    all().into_iter().find(|pad| key(pad) == id)
}

/// Chrome ends the name with the numbers of USB, Firefox begins with them.
fn described(id: &str) -> (String, String, String) {
    let hex = |text: &str| (text.len() == 4 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("0x{}", text.to_lowercase()));
    let after = |mark: &str| id.split_once(mark).and_then(|(_, rest)| hex(rest.get(..4)?));
    if let (Some(vendor), Some(product)) = (after("Vendor: "), after("Product: ")) {
        return (id.split(" (").next().unwrap_or(id).to_owned(), vendor, product);
    }
    let mut parts = id.splitn(3, '-');
    if let (Some(vendor), Some(product), Some(name)) = (parts.next().and_then(hex), parts.next().and_then(hex), parts.next()) {
        return (name.to_owned(), vendor, product);
    }
    (id.split(" (").next().unwrap_or(id).to_owned(), String::new(), String::new())
}

pub fn list() -> Vec<Pad> {
    all().iter().map(|pad| {
        let (name, vendor, product) = described(&pad.id());
        Pad { id: key(pad), name, vendor, product }
    }).collect()
}

pub fn rumble(id: &str, low: u16, high: u16) {
    let motors = find(id).and_then(|pad| Reflect::get(&pad, &"vibrationActuator".into()).ok()).filter(JsValue::is_truthy);
    if let Some(motors) = motors {
        let how = Object::new();
        for (name, value) in [("duration", f64::from(RUMBLE_MS)), ("strongMagnitude", f64::from(low) / 65535.0), ("weakMagnitude", f64::from(high) / 65535.0)] {
            let _ = Reflect::set(&how, &name.into(), &value.into());
        }
        // Nobody waits for the end of it.
        let _ = motors.unchecked_into::<Motors>().play("dual-rumble", &how);
    }
}

fn state(pad: &Gamepad) -> State {
    let mut state = State::default();
    for (i, button) in pad.buttons().iter().enumerate() {
        let button: web_sys::GamepadButton = button.unchecked_into();
        match i {
            6 | 7 => state.triggers[i - 6] = (button.value() * 255.0).round() as u8,
            _ if button.pressed() => state.buttons |= BUTTONS.get(i).copied().unwrap_or(0),
            _ => {}
        }
    }
    let axes = pad.axes();
    let axis = |i: u32| (axes.get(i).as_f64().unwrap_or(0.0).clamp(-1.0, 1.0) * 32767.0).round() as i16;
    // Down is positive there.
    state.left = [axis(0), -axis(1)];
    state.right = [axis(2), -axis(3)];
    state
}

/// Reads a gamepad until it is dropped.
pub struct Capture {
    task: AbortHandle,
    gone: Arc<AtomicBool>,
}

impl Capture {
    /// `sink` gets `None` last, when the gamepad is gone.
    pub fn start(id: &str, mut sink: impl FnMut(Option<State>) + Send + 'static) -> Option<Self> {
        find(id)?;
        let id = id.to_owned();
        let gone = Arc::new(AtomicBool::new(false));
        let tell = gone.clone();
        let task = spawn(async move {
            let mut last: Option<(State, Instant)> = None;
            while let Some(pad) = find(&id) {
                let state = state(&pad);
                if last.is_none_or(|(before, at)| before != state || at.elapsed() >= REPEAT) {
                    last = Some((state, Instant::now()));
                    sink(Some(state));
                }
                sleep(POLL).await;
            }
            tell.store(true, Ordering::Relaxed);
            sink(None);
        });
        Some(Self { task: task.abort_handle(), gone })
    }

    pub fn runs(&self) -> bool {
        !self.gone.load(Ordering::Relaxed)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.task.abort();
    }
}
