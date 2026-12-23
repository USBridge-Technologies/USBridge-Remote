//! Keeps whoever controls this computer remotely from clicking in the agent's
//! window. A streamer's input carries a mark that a real mouse does not have.

#[cfg(windows)]
pub use windows::set;

/// Whether this system can tell the two apart.
pub const SUPPORTED: bool = cfg!(windows);

#[cfg(not(windows))]
pub fn set(_on: bool) {}

#[cfg(windows)]
mod windows {
    use std::{
        ptr::null_mut,
        sync::{Mutex, PoisonError, mpsc},
        thread::JoinHandle,
    };

    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::Threading::{GetCurrentProcessId, GetCurrentThreadId},
        UI::WindowsAndMessaging::{
            CallNextHookEx, DispatchMessageW, GA_ROOT, GetAncestor, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, HC_ACTION, HTMINBUTTON, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
            LLMHF_INJECTED, MSLLHOOKSTRUCT, PostThreadMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_MOUSEMOVE,
            WM_NCHITTEST, WM_QUIT, WindowFromPoint,
        },
    };

    /// The thread the hooks live on, which has to answer them.
    static HOOKS: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

    pub fn set(on: bool) {
        let mut hooks = HOOKS.lock().unwrap_or_else(PoisonError::into_inner);
        match (on, hooks.take()) {
            (true, Some(running)) if !running.1.is_finished() => *hooks = Some(running),
            (true, _) => {
                let (tell, started) = mpsc::channel();
                let thread = std::thread::spawn(move || run(&tell));
                *hooks = started.recv().ok().map(|id| (id, thread));
            }
            (false, Some((id, thread))) => {
                // SAFETY: passes no pointers; a thread that is gone is an error.
                unsafe { PostThreadMessageW(id, WM_QUIT, 0, 0) };
                let _ = thread.join();
            }
            (false, None) => {}
        }
    }

    fn run(started: &mpsc::Sender<u32>) {
        // SAFETY: both procedures have the signature their hook asks for and
        // live as long as the program. The hooks are removed before the
        // thread, which has to pump messages for them, ends. `message` is
        // valid for each call.
        unsafe {
            let mut message = std::mem::zeroed();
            let hooks = [SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), null_mut(), 0), SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), null_mut(), 0)];
            if hooks.iter().all(|hook| !hook.is_null()) {
                let _ = started.send(GetCurrentThreadId());
                while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                    DispatchMessageW(&raw const message);
                }
            } else {
                tracing::warn!(target: "agent", error = %std::io::Error::last_os_error(), "remote clicks cannot be kept out");
            }
            for hook in hooks.into_iter().filter(|hook| !hook.is_null()) {
                UnhookWindowsHookEx(hook);
            }
        }
    }

    unsafe extern "system" fn mouse(code: i32, message: WPARAM, event: LPARAM) -> LRESULT {
        // SAFETY: with HC_ACTION the system passes a valid event.
        unsafe {
            // The pointer may still move across, or it could never leave.
            if code == HC_ACTION as i32 && message != WM_MOUSEMOVE as usize {
                let event = &*(event as *const MSLLHOOKSTRUCT);
                if event.flags & LLMHF_INJECTED != 0 && ours(WindowFromPoint(event.pt)) && !on_minimize(event.pt) {
                    return 1;
                }
            }
            CallNextHookEx(null_mut(), code, message, event)
        }
    }

    unsafe extern "system" fn keyboard(code: i32, message: WPARAM, event: LPARAM) -> LRESULT {
        // SAFETY: as above.
        unsafe {
            if code == HC_ACTION as i32 && (*(event as *const KBDLLHOOKSTRUCT)).flags & LLKHF_INJECTED != 0 && ours(GetForegroundWindow()) {
                return 1;
            }
            CallNextHookEx(null_mut(), code, message, event)
        }
    }

    fn ours(window: HWND) -> bool {
        let mut process = 0;
        // SAFETY: `process` is valid for the call; a bad window is refused.
        unsafe { !window.is_null() && GetWindowThreadProcessId(window, &raw mut process) != 0 && process == GetCurrentProcessId() }
    }

    /// A remote user may put the window away.
    fn on_minimize(at: POINT) -> bool {
        let place = (at.x as u16 as u32 | (at.y as u16 as u32) << 16) as LPARAM;
        let mut part = 0;
        // SAFETY: `part` is valid for the call, which gives up after 50 ms.
        unsafe {
            let window = GetAncestor(WindowFromPoint(at), GA_ROOT);
            !window.is_null() && SendMessageTimeoutW(window, WM_NCHITTEST, 0, place, SMTO_ABORTIFHUNG, 50, &raw mut part) != 0 && part == HTMINBUTTON as usize
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn turns_on_and_off() {
            set(true);
            set(true);
            assert!(HOOKS.lock().unwrap().as_ref().is_some_and(|(_, thread)| !thread.is_finished()));
            set(false);
            assert!(HOOKS.lock().unwrap().is_none());
            assert!(!ours(null_mut()));
        }
    }
}
