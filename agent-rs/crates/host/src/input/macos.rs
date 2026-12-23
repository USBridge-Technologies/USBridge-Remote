//! macOS: events made up for the whole system. The user allows it under
//! "Accessibility".

use std::{ffi::c_void, io, ptr};

use super::{Area, Button, Hand, Key};

type Event = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    origin: Point,
    size: Point,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const c_void) -> Event;
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> Event;
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: Point, button: u32) -> Event;
    fn CGEventCreateScrollWheelEvent2(source: *const c_void, unit: u32, wheels: u32, one: i32, two: i32, three: i32) -> Event;
    fn CGEventKeyboardSetUnicodeString(event: Event, length: usize, text: *const u16);
    fn CGEventGetLocation(event: Event) -> Point;
    fn CGEventPost(tap: u32, event: Event);
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> Rect;
    fn CFRelease(what: *const c_void);
}

const LINES: u32 = 1;
const MOVED: u32 = 5;

/// Kinds of events: down, up, moved while down.
fn kinds(button: Button) -> (u32, u32, u32) {
    match button {
        Button::Left => (1, 2, 6),
        Button::Right => (3, 4, 7),
        Button::Middle => (25, 26, 27),
    }
}

/// Sends an event and frees it.
fn post(event: Event) -> io::Result<()> {
    if event.is_null() {
        return Err(io::Error::other("macOS made no event"));
    }
    // SAFETY: the event is ours and used for the last time.
    unsafe {
        CGEventPost(0, event);
        CFRelease(event);
    }
    Ok(())
}

fn pointer() -> Point {
    // SAFETY: the event is checked, asked and freed.
    unsafe {
        let event = CGEventCreate(ptr::null());
        if event.is_null() {
            return Point { x: 0.0, y: 0.0 };
        }
        let at = CGEventGetLocation(event);
        CFRelease(event);
        at
    }
}

#[derive(Default)]
pub struct System {
    down: Option<Button>,
}

impl System {
    fn moved(&self, at: Point) -> io::Result<()> {
        let (kind, button) = self.down.map_or((MOVED, 0), |b| (kinds(b).2, b as u32));
        // SAFETY: plain values; `post` checks the result.
        post(unsafe { CGEventCreateMouseEvent(ptr::null(), kind, at, button) })
    }
}

impl Hand for System {
    fn key(&mut self, key: &Key, down: bool) -> io::Result<()> {
        // SAFETY: plain values; `post` checks the result.
        post(unsafe { CGEventCreateKeyboardEvent(ptr::null(), key.mac, down) })
    }

    fn text(&mut self, text: &str) -> io::Result<()> {
        let mut units = [0; 2];
        for letter in text.chars() {
            let units = letter.encode_utf16(&mut units);
            for down in [true, false] {
                // SAFETY: the text lives longer than the call that copies it.
                let event = unsafe {
                    let event = CGEventCreateKeyboardEvent(ptr::null(), 0, down);
                    if !event.is_null() {
                        CGEventKeyboardSetUnicodeString(event, units.len(), units.as_ptr());
                    }
                    event
                };
                post(event)?;
            }
        }
        Ok(())
    }

    fn button(&mut self, button: Button, down: bool) -> io::Result<()> {
        let (pressed, released, _) = kinds(button);
        self.down = down.then_some(button);
        // SAFETY: plain values; `post` checks the result.
        post(unsafe { CGEventCreateMouseEvent(ptr::null(), if down { pressed } else { released }, pointer(), button as u32) })
    }

    fn move_by(&mut self, x: i32, y: i32) -> io::Result<()> {
        let at = pointer();
        self.moved(Point { x: at.x + f64::from(x), y: at.y + f64::from(y) })
    }

    fn move_to(&mut self, x: u16, y: u16, on: Option<Area>) -> io::Result<()> {
        let area = on.unwrap_or_else(|| {
            // SAFETY: plain questions.
            let main = unsafe { CGDisplayBounds(CGMainDisplayID()) };
            Area { x: main.origin.x as i32, y: main.origin.y as i32, width: main.size.x as i32, height: main.size.y as i32 }
        });
        let (x, y) = area.at(x, y);
        self.moved(Point { x: x.into(), y: y.into() })
    }

    fn wheel(&mut self, clicks: i32) -> io::Result<()> {
        // SAFETY: plain values; `post` checks the result.
        post(unsafe { CGEventCreateScrollWheelEvent2(ptr::null(), LINES, 1, clicks, 0, 0) })
    }
}

/// The language keys type in.
pub fn layout() -> io::Result<String> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn set_layout(_: &str) -> io::Result<String> {
    layout()
}
