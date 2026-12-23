//! Windows gives this program scaled places unless a thread asks for others.

use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};

pub fn real<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: only this thread changes, and it changes back.
    let before = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let result = work();
    if !before.is_null() {
        // SAFETY: the same as above.
        unsafe { SetThreadDpiAwarenessContext(before) };
    }
    result
}
