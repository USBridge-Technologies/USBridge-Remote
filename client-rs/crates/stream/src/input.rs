//! Input the video window cannot get by itself: raw mouse movement for games,
//! and the keys the system acts on.

use std::{ffi::c_int, ptr::null_mut, sync::{Arc, Mutex, MutexGuard, PoisonError}};

use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    UI::WindowsAndMessaging::{CallNextHookEx, GetForegroundWindow, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYUP, WM_SYSKEYUP},
};

use crate::ffi;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Moved { dx: i32, dy: i32 },
    /// Numbered as `MouseButton`.
    Button { button: i32, pressed: bool },
    /// Whole clicks of the wheel; up and right are positive.
    Scrolled { vertical: i32, horizontal: i32 },
}

type MouseListener = Arc<dyn Fn(MouseEvent) + Send + Sync>;
type KeyListener = Arc<dyn Fn(u8, bool) + Send + Sync>;

struct Grab {
    window: usize,
    listener: KeyListener,
    /// Keys whose press was taken. Only their release is taken too, or the
    /// system would think a key held before the grab is still down.
    down: [bool; 256],
}

static MOUSE: Mutex<Option<MouseListener>> = Mutex::new(None);
static GRAB: Mutex<Option<Grab>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn mouse(event: MouseEvent) {
    let listener = lock(&MOUSE).clone();
    if let Some(listener) = listener {
        listener(event);
    }
}

// Named as mouse_capture_windows.c calls them.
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

/// Hides the pointer, keeps it inside a window and reports how the mouse
/// moves. For the window's thread, which also has to drop it.
pub struct MouseCapture(std::marker::PhantomData<*const ()>);

impl MouseCapture {
    pub fn start(window: usize, listener: impl Fn(MouseEvent) + Send + Sync + 'static) -> Option<Self> {
        let mut slot = lock(&MOUSE);
        if slot.is_some() {
            return None;
        }
        // SAFETY: a bad handle makes it fail. Events come later, on this thread.
        if unsafe { ffi::usbridge_mouse_capture_start(window) } == 0 {
            return None;
        }
        *slot = Some(Arc::new(listener));
        Some(Self(std::marker::PhantomData))
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        // SAFETY: started, on this thread. The video window then listens again.
        unsafe {
            ffi::usbridge_mouse_capture_stop();
            ffi::vk_video_reregister_raw_input();
        }
        *lock(&MOUSE) = None;
    }
}

/// Takes every key while a window is in front, also Alt+Tab and the Windows
/// key. For a thread that runs a message loop, which also has to drop it.
pub struct KeyGrab(HHOOK);

impl KeyGrab {
    /// The listener gets virtual-key codes that tell left from right.
    pub fn start(window: usize, listener: impl Fn(u8, bool) + Send + Sync + 'static) -> Option<Self> {
        let mut grab = lock(&GRAB);
        if grab.is_some() {
            return None;
        }
        // SAFETY: a system-wide hook with a function of this program.
        let hook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), null_mut(), 0) };
        if hook.is_null() {
            return None;
        }
        *grab = Some(Grab { window, listener: Arc::new(listener), down: [false; 256] });
        Some(Self(hook))
    }
}

impl Drop for KeyGrab {
    fn drop(&mut self) {
        // SAFETY: installed, and removed once.
        unsafe { UnhookWindowsHookEx(self.0) };
        *lock(&GRAB) = None;
    }
}

/// Whether the key is taken, and who to tell.
fn take(grab: &mut Grab, key: u8, pressed: bool, in_front: bool) -> Option<KeyListener> {
    let held = &mut grab.down[usize::from(key)];
    let taken = if pressed { in_front } else { *held };
    *held = pressed && in_front;
    taken.then(|| grab.listener.clone())
}

unsafe extern "system" fn on_key(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: what the system passes for this code.
        let info = unsafe { &*(data as *const KBDLLHOOKSTRUCT) };
        let pressed = !matches!(message as u32, WM_KEYUP | WM_SYSKEYUP);
        if info.flags & LLKHF_INJECTED == 0 && let Ok(key) = u8::try_from(info.vkCode) {
            // SAFETY: no arguments.
            let front = unsafe { GetForegroundWindow() } as usize;
            let listener = lock(&GRAB).as_mut().and_then(|grab| {
                let in_front = front == grab.window;
                take(grab, key, pressed, in_front)
            });
            if let Some(listener) = listener {
                listener(key, pressed);
                return 1;
            }
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(null_mut(), code, message, data) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_held_before_the_grab_is_released_to_the_system() {
        let mut grab = Grab { window: 1, listener: Arc::new(|_, _| {}), down: [false; 256] };
        assert!(take(&mut grab, 0xA2, false, true).is_none(), "its press was not ours");
        assert!(take(&mut grab, 0x41, true, true).is_some());
        assert!(take(&mut grab, 0x41, false, false).is_some(), "its press was, though the window left the front");
        assert!(take(&mut grab, 0x41, true, false).is_none());
        assert!(take(&mut grab, 0x41, false, true).is_none());
    }
}
