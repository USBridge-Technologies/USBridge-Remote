//! Opens the window as the icon beside the clock does, also after Windows has
//! lost its size, and tells how large it is. Fails if it is not as before.

use std::{cell::Cell, rc::Rc, time::Duration};

use slint::{ComponentHandle, Timer, winit_030::{EventResult, WinitWindowAccessor}};
use usbridge_agent::{scale, tray, ui::AgentWindow};

/// Leaves a minimized window with nothing but its frame for when it opens.
#[cfg(windows)]
fn lose_size(window: &AgentWindow) {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::{GetWindowPlacement, SetWindowPlacement, WINDOWPLACEMENT}};
    let handle = window.window().with_winit_window(|w| w.window_handle().map(|h| h.as_raw()));
    let Some(Ok(RawWindowHandle::Win32(handle))) = handle else { return };
    // SAFETY: the window is there, and the structure is as long as it says.
    unsafe {
        let mut place: WINDOWPLACEMENT = std::mem::zeroed();
        place.length = size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(handle.hwnd.get() as _, &mut place);
        place.rcNormalPosition = RECT { left: 1, top: 0, right: 27, bottom: 71 };
        SetWindowPlacement(handle.hwnd.get() as _, &place);
    }
}

#[cfg(not(windows))]
fn lose_size(_: &AgentWindow) {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let window = AgentWindow::new()?;
    window.window().on_winit_window_event(|window, event| if scale::hear(window, event) { EventResult::PreventDefault } else { EventResult::Propagate });
    let (first, wrong) = (Rc::new(Cell::new(None)), Rc::new(Cell::new(false)));
    let mut at = 300;
    let mut step = |what: &'static str, before: fn(&AgentWindow)| {
        let weak = window.as_weak();
        Timer::single_shot(Duration::from_millis(at), move || before(&weak.unwrap()));
        let weak = window.as_weak();
        Timer::single_shot(Duration::from_millis(at + 700), move || tray::open(&weak.unwrap()));
        let (weak, first, wrong) = (window.as_weak(), first.clone(), wrong.clone());
        Timer::single_shot(Duration::from_millis(at + 2000), move || {
            let (size, minimized) = weak.unwrap().window().with_winit_window(|w| (w.inner_size(), w.is_minimized())).unwrap();
            println!("{what}: {size:?}, minimized: {minimized:?}");
            let usual = first.get().unwrap_or(size);
            first.set(Some(usual));
            wrong.set(wrong.get() || size != usual || size.width == 0);
        });
        at += 2200;
    };
    step("first", |_| {});
    step("while open", |_| {});
    step("after closing", |w| w.hide().unwrap());
    step("minimized", |w| w.window().set_minimized(true));
    step("without its size", |w| {
        w.window().set_minimized(true);
        lose_size(w);
    });
    Timer::single_shot(Duration::from_millis(at), || slint::quit_event_loop().unwrap());
    slint::run_event_loop_until_quit()?;
    if wrong.get() { Err("the window is not as it was".into()) } else { Ok(()) }
}
