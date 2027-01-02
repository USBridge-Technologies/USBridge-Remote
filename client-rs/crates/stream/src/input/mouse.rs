//! The C code that captures the mouse, and who hears of it.

use std::{ffi::c_int, sync::{Arc, Mutex}};

use super::{MouseEvent, lock};

type Listener = Arc<dyn Fn(MouseEvent) + Send + Sync>;

static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

/// The listener hears of the mouse if `begin` works. One at a time.
pub fn listen(listener: impl Fn(MouseEvent) + Send + Sync + 'static, begin: impl FnOnce() -> bool) -> bool {
    let mut slot = lock(&LISTENER);
    if slot.is_some() || !begin() {
        return false;
    }
    *slot = Some(Arc::new(listener));
    true
}

/// Once the C code has stopped: it may wait for the thread that calls the listener.
pub fn forget() {
    *lock(&LISTENER) = None;
}

fn tell(event: MouseEvent) {
    let listener = lock(&LISTENER).clone();
    if let Some(listener) = listener {
        listener(event);
    }
}

// Named as mouse_capture_*.c and mouse_capture_darwin.m call them.
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureMove(dx: c_int, dy: c_int) {
    tell(MouseEvent::Moved { dx, dy });
}
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureButton(button: c_int, pressed: c_int) {
    tell(MouseEvent::Button { button, pressed: pressed != 0 });
}
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureScroll(vertical: c_int) {
    tell(MouseEvent::Scrolled { vertical, horizontal: 0 });
}
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureHScroll(horizontal: c_int) {
    tell(MouseEvent::Scrolled { vertical: 0, horizontal });
}
