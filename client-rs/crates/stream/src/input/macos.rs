use std::{ffi::c_int, sync::{Arc, Mutex, MutexGuard, PoisonError}};

use super::MouseEvent;
use crate::ffi;

type MouseListener = Arc<dyn Fn(MouseEvent) + Send + Sync>;

static MOUSE: Mutex<Option<MouseListener>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn mouse(event: MouseEvent) {
    let listener = lock(&MOUSE).clone();
    if let Some(listener) = listener {
        listener(event);
    }
}

// Named as mouse_capture_darwin.m calls them.
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureMove(dx: c_int, dy: c_int) {
    mouse(MouseEvent::Moved { dx, dy });
}
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureButton(button: c_int, pressed: c_int) {
    mouse(MouseEvent::Button { button, pressed: pressed != 0 });
}
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureScroll(vertical: c_int) {
    mouse(MouseEvent::Scrolled { vertical, horizontal: 0 });
}
#[unsafe(no_mangle)]
extern "C" fn goMouseCaptureHScroll(horizontal: c_int) {
    mouse(MouseEvent::Scrolled { vertical: 0, horizontal });
}

/// Hides the pointer, keeps it in place and reports how the mouse moves, with
/// a monitor of the app's own events: no permission is asked for. For the main
/// thread, which also has to drop it.
pub struct MouseCapture(std::marker::PhantomData<*const ()>);

impl MouseCapture {
    /// `view` is an `NSView` of the window.
    pub fn start(view: usize, listener: impl Fn(MouseEvent) + Send + Sync + 'static) -> Option<Self> {
        let mut slot = lock(&MOUSE);
        if slot.is_some() {
            return None;
        }
        let mut window = 0;
        // SAFETY: a bad view makes them fail. Events come later, on this thread.
        if unsafe { ffi::us_mac_window_of(view, &mut window) } == 0 || unsafe { ffi::usbridge_mouse_capture_start(window) } == 0 {
            return None;
        }
        *slot = Some(Arc::new(listener));
        Some(Self(std::marker::PhantomData))
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        // SAFETY: started, on this thread.
        unsafe { ffi::usbridge_mouse_capture_stop() };
        *lock(&MOUSE) = None;
    }
}

/// The system keeps Cmd+Tab and the like without asking for Accessibility,
/// so keys reach the session as window events, in full screen too.
pub struct KeyGrab(());

impl KeyGrab {
    pub fn start(_view: usize, _listener: impl Fn(u8, bool) -> bool + Send + Sync + 'static) -> Option<Self> {
        Some(Self(()))
    }
}
