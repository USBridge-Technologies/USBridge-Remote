use super::{MouseEvent, mouse};
use crate::ffi;

/// Hides the pointer, keeps it in place and reports how the mouse moves, with
/// a monitor of the app's own events: no permission is asked for. For the main
/// thread, which also has to drop it.
pub struct MouseCapture(std::marker::PhantomData<*const ()>);

impl MouseCapture {
    /// `view` is an `NSView` of the window.
    pub fn start(view: usize, listener: impl Fn(MouseEvent) + Send + Sync + 'static) -> Option<Self> {
        let mut window = 0;
        // SAFETY: a bad view makes them fail. Events come later, on this thread.
        let begin = || unsafe { ffi::us_mac_window_of(view, &mut window) != 0 && ffi::usbridge_mouse_capture_start(window) != 0 };
        mouse::listen(listener, begin).then_some(Self(std::marker::PhantomData))
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        // SAFETY: started, on this thread.
        unsafe { ffi::usbridge_mouse_capture_stop() };
        mouse::forget();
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
