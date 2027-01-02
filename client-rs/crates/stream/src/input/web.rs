//! What a browser lets a page take: the mouse until Esc is pressed, and the
//! keys of the system in full screen.

use std::{cell::Cell, rc::Rc};

use wasm_bindgen::{JsCast, closure::Closure, prelude::wasm_bindgen};
use web_sys::{Document, Event, HtmlElement, MouseEvent as Mouse, WheelEvent};

use super::MouseEvent;
use crate::video::web::document;

/// Pixels the page scrolls by for a click of the wheel.
const CLICK: f64 = 100.0;

#[wasm_bindgen]
extern "C" {
    /// Chrome and Edge only.
    type Keyboard;
    #[wasm_bindgen(thread_local_v2, js_namespace = navigator, js_name = keyboard)]
    static KEYBOARD: Option<Keyboard>;
    #[wasm_bindgen(method)]
    fn lock(this: &Keyboard) -> js_sys::Promise;
    #[wasm_bindgen(method)]
    fn unlock(this: &Keyboard);
}

/// A listener of the page, for as long as this is kept.
struct Listener {
    page: Document,
    name: &'static str,
    call: Closure<dyn FnMut(Event)>,
}

impl Listener {
    fn new(name: &'static str, call: impl FnMut(Event) + 'static) -> Option<Self> {
        let (page, call) = (document(), Closure::new(call));
        page.add_event_listener_with_callback(name, call.as_ref().unchecked_ref()).ok()?;
        Some(Self { page, name, call })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.page.remove_event_listener_with_callback(self.name, self.call.as_ref().unchecked_ref());
    }
}

/// Hides the pointer, keeps it in place and reports how the mouse moves.
pub struct MouseCapture {
    _listeners: Vec<Listener>,
}

impl MouseCapture {
    /// Only right after the user did something, as browsers want it.
    pub fn start(_window: usize, listener: impl Fn(MouseEvent) + Send + Sync + 'static) -> Option<Self> {
        let tell = Rc::new(listener);
        let on = |name, event: fn(&Mouse) -> Option<MouseEvent>| {
            let tell = tell.clone();
            Listener::new(name, move |raw| {
                if let Some(event) = event(raw.unchecked_ref()) {
                    tell(event);
                }
            })
        };
        // The browser numbers them 0 to 4, in the same order.
        let moved = on("mousemove", |m| Some(MouseEvent::Moved { dx: m.movement_x(), dy: m.movement_y() }))?;
        let down = on("mousedown", |m| Some(MouseEvent::Button { button: i32::from(m.button()) + 1, pressed: true }))?;
        let up = on("mouseup", |m| Some(MouseEvent::Button { button: i32::from(m.button()) + 1, pressed: false }))?;
        let wheel = {
            let (tell, rest) = (tell.clone(), Cell::new((0.0, 0.0)));
            Listener::new("wheel", move |raw| {
                let wheel: &WheelEvent = raw.unchecked_ref();
                let unit = if wheel.delta_mode() == WheelEvent::DOM_DELTA_PIXEL { 1.0 } else { CLICK / 3.0 };
                let (up, right) = rest.get();
                let (up, right) = (up - wheel.delta_y() * unit / CLICK, right + wheel.delta_x() * unit / CLICK);
                rest.set((up.fract(), right.fract()));
                if up.trunc() != 0.0 || right.trunc() != 0.0 {
                    tell(MouseEvent::Scrolled { vertical: up as i32, horizontal: right as i32 });
                }
            })?
        };
        let (held, lost) = (Cell::new(false), tell.clone());
        let changed = Listener::new("pointerlockchange", move |_| {
            if document().pointer_lock_element().is_some() {
                held.set(true);
            } else if held.replace(false) {
                lost(MouseEvent::Lost);
            }
        })?;
        // Not now, says the browser: the page is not in front, or the user
        // has only just pressed Esc.
        let refused = Listener::new("pointerlockerror", move |_| tell(MouseEvent::Lost))?;
        document().query_selector("canvas").ok()??.unchecked_into::<HtmlElement>().request_pointer_lock();
        Some(Self { _listeners: vec![moved, down, up, wheel, changed, refused] })
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        self._listeners.clear();
        document().exit_pointer_lock();
    }
}

/// In full screen the browser leaves Alt+Tab, Esc and the like to the page,
/// which has them as keys of its window.
pub struct KeyGrab(());

impl KeyGrab {
    pub fn start(_window: usize, _listener: impl Fn(u8, bool) -> bool + Send + Sync + 'static) -> Option<Self> {
        let _ = KEYBOARD.with(|keyboard| keyboard.as_ref().map(Keyboard::lock))?;
        Some(Self(()))
    }
}

impl Drop for KeyGrab {
    fn drop(&mut self) {
        KEYBOARD.with(|keyboard| keyboard.as_ref().map(Keyboard::unlock));
    }
}
