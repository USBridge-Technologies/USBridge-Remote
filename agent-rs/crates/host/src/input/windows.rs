//! Windows: `SendInput`. It reaches only the desktop its thread is on.

use std::{cell::Cell, io, ptr};

use windows_sys::Win32::{Foundation::GENERIC_ALL, System::{StationsAndDesktops::{CloseDesktop, GetThreadDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop, SetThreadDesktop, UOI_NAME}, Threading::GetCurrentThreadId}, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN, SetCursorPos, WHEEL_DELTA}}};

use super::{Area, Button, Hand, Key};
use crate::pixels;

#[derive(Default)]
pub struct System {}

/// The service's engine works on the login screen, too, which is another
/// desktop. Everybody else stays on the one they are on.
fn follow_desktop() {
    thread_local!(static OWN: Cell<HDESK> = const { Cell::new(ptr::null_mut()) });
    let name = |desk: HDESK| {
        let mut name = [0_u16; 64];
        // SAFETY: the name has the size told.
        unsafe { GetUserObjectInformationW(desk, UOI_NAME, name.as_mut_ptr().cast(), size_of_val(&name) as u32, ptr::null_mut()) };
        name
    };
    // SAFETY: a handle is closed only if this function opened it and the
    // thread does not use it.
    unsafe {
        let shown = OpenInputDesktop(0, 0, GENERIC_ALL);
        if shown.is_null() {
            return;
        }
        let unused = if name(shown) != name(GetThreadDesktop(GetCurrentThreadId())) && SetThreadDesktop(shown) != 0 { OWN.replace(shown) } else { shown };
        if !unused.is_null() {
            CloseDesktop(unused);
        }
    }
}

fn send(events: &[INPUT]) -> io::Result<()> {
    follow_desktop();
    // SAFETY: the events and their number and size belong together.
    let sent = unsafe { SendInput(events.len() as u32, events.as_ptr(), size_of::<INPUT>() as i32) };
    if sent as usize == events.len() { Ok(()) } else { Err(io::Error::last_os_error()) }
}

fn key(scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn mouse(x: i32, y: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x, dy: y, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

impl Hand for System {
    fn key(&mut self, k: &Key, down: bool) -> io::Result<()> {
        send(&[key(k.scan, KEYEVENTF_SCANCODE | if k.extended { KEYEVENTF_EXTENDEDKEY } else { 0 } | if down { 0 } else { KEYEVENTF_KEYUP })])
    }

    fn text(&mut self, text: &str) -> io::Result<()> {
        let events: Vec<INPUT> = text.encode_utf16().flat_map(|unit| [key(unit, KEYEVENTF_UNICODE), key(unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]).collect();
        // Not all at once: the queue of a window has an end.
        events.chunks(256).try_for_each(send)
    }

    fn button(&mut self, button: Button, down: bool) -> io::Result<()> {
        let flags = match (button, down) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        };
        send(&[mouse(0, 0, 0, flags)])
    }

    fn move_by(&mut self, x: i32, y: i32) -> io::Result<()> {
        send(&[mouse(x, y, 0, MOUSEEVENTF_MOVE)])
    }

    fn move_to(&mut self, x: u16, y: u16, on: Option<Area>) -> io::Result<()> {
        pixels::real(|| {
            // SAFETY: plain questions about the main screen.
            let main = || unsafe { Area { x: 0, y: 0, width: GetSystemMetrics(SM_CXSCREEN), height: GetSystemMetrics(SM_CYSCREEN) } };
            let (x, y) = on.unwrap_or_else(main).at(x, y);
            // SAFETY: takes two numbers.
            if unsafe { SetCursorPos(x, y) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
        })
    }

    fn wheel(&mut self, clicks: i32) -> io::Result<()> {
        send(&[mouse(0, 0, clicks * WHEEL_DELTA as i32, MOUSEEVENTF_WHEEL)])
    }
}

/// The language keys type in.
pub fn layout() -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn set_layout(_: &str) -> io::Result<String> {
    layout()
}
