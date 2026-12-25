use std::{ffi::{c_int, c_ulong}, marker::PhantomData, sync::{Arc, Mutex, MutexGuard, PoisonError}};

use super::MouseEvent;
use crate::{Window, ffi};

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

// Named as mouse_capture_linux.c and mouse_capture_wl_linux.c call them.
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

/// Hides the pointer, keeps it in the window and reports how the mouse moves:
/// raw events of XInput 2, or a locked pointer on Wayland. Events come on a
/// thread of its own; the thread that starts it has to drop it.
pub struct MouseCapture {
    wayland: bool,
    _here: PhantomData<*const ()>,
}

impl MouseCapture {
    pub fn start(window: Window, listener: impl Fn(MouseEvent) + Send + Sync + 'static) -> Option<Self> {
        let mut slot = lock(&MOUSE);
        if slot.is_some() {
            return None;
        }
        // SAFETY: a bad handle makes them fail.
        let started = unsafe {
            match window {
                Window::X11 { window, .. } => ffi::usbridge_mouse_capture_start(window),
                Window::Wayland { display, surface } => ffi::usbridge_mouse_capture_wl_start(display, surface),
            }
        };
        if started == 0 {
            return None;
        }
        *slot = Some(Arc::new(listener));
        Some(Self { wayland: matches!(window, Window::Wayland { .. }), _here: PhantomData })
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        // Not under the lock: it waits for the thread that calls the listener.
        // SAFETY: started, on this thread.
        unsafe { if self.wayland { ffi::usbridge_mouse_capture_wl_stop() } else { ffi::usbridge_mouse_capture_stop() } };
        *lock(&MOUSE) = None;
    }
}

/// Keeps the desktop from acting on keys, also Alt+Tab and the Super key, while
/// the window has the keyboard. They reach it as window events, so the listener
/// hears of none. For the thread of the window, which also has to drop it.
pub struct KeyGrab {
    window: Window,
    _here: PhantomData<*const ()>,
}

/// X.h: GrabModeAsync, CurrentTime.
const ASYNC: c_int = 1;
const NOW: c_ulong = 0;

impl KeyGrab {
    pub fn start(window: Window, _listener: impl Fn(u8, bool) -> bool + Send + Sync + 'static) -> Option<Self> {
        match window {
            Window::X11 { .. } => {
                let grab = Self { window, _here: PhantomData };
                grab.follow_focus(true);
                Some(grab)
            }
            // The compositor sees to the focus itself.
            // SAFETY: a bad handle makes it fail.
            Window::Wayland { display, surface } => (unsafe { ffi::us_wl_keys_grab(display, surface) } != 0).then_some(Self { window, _here: PhantomData }),
        }
    }

    /// X11 would keep the keys here when another window gets the focus.
    pub fn follow_focus(&self, focused: bool) {
        if let Window::X11 { display, window } = self.window {
            // SAFETY: the connection of the window, on its thread. The grab is
            // of that connection, so the window still gets every key.
            unsafe {
                if focused {
                    let refused = ffi::XGrabKeyboard(display, window as c_ulong, 1, ASYNC, ASYNC, NOW);
                    if refused != 0 {
                        tracing::warn!(target: "input", refused, "the desktop keeps its shortcuts");
                    }
                } else {
                    ffi::XUngrabKeyboard(display, NOW);
                }
                ffi::XFlush(display);
            }
        }
    }
}

impl Drop for KeyGrab {
    fn drop(&mut self) {
        match self.window {
            Window::X11 { .. } => self.follow_focus(false),
            // SAFETY: grabbed, on this thread.
            Window::Wayland { .. } => unsafe { ffi::us_wl_keys_release() },
        }
    }
}
