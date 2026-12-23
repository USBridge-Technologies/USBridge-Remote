//! macOS: CoreGraphics. Switching a monitor off is something it does only
//! for those who know the name of a private function, and it forgets the
//! ones that are off: a file remembers them.

#[path = "macos_made.rs"]
mod made;

use std::{ffi::{CStr, c_char, c_void}, fs, path::PathBuf, process::Command, ptr, thread::sleep, time::{Duration, Instant}};

use serde::{Deserialize, Serialize};

use super::{Area, Monitor, Picture, Result, ScreenError, Screens};

const COMES_ON: Duration = Duration::from_secs(3);
/// Until the user logs out.
const SESSION: u32 = 1;
const UTF8: u32 = 0x0800_0100;
/// What the virtual display of the agent says it is.
const OURS: (u32, u32, u32) = (0x5553, 0x4256, 0x5553_4256);

type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGGetActiveDisplayList(most: u32, list: *mut u32, count: *mut u32) -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> Rect;
    fn CGDisplayIsMain(display: u32) -> u32;
    fn CGDisplayIsBuiltin(display: u32) -> u32;
    fn CGDisplayVendorNumber(display: u32) -> u32;
    fn CGDisplayModelNumber(display: u32) -> u32;
    fn CGDisplaySerialNumber(display: u32) -> u32;
    fn CGDisplayCopyAllDisplayModes(display: u32, options: Ref) -> Ref;
    fn CGDisplayModeGetPixelWidth(mode: Ref) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: Ref) -> usize;
    fn CGBeginDisplayConfiguration(change: *mut Ref) -> i32;
    fn CGConfigureDisplayOrigin(change: Ref, display: u32, x: i32, y: i32) -> i32;
    fn CGConfigureDisplayMirrorOfDisplay(change: Ref, display: u32, of: u32) -> i32;
    fn CGCompleteDisplayConfiguration(change: Ref, how_long: u32) -> i32;
    fn CGCancelDisplayConfiguration(change: Ref) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(what: Ref);
    fn CFArrayGetCount(list: Ref) -> isize;
    fn CFArrayGetValueAtIndex(list: Ref, at: isize) -> Ref;
    fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
    fn CFStringGetCString(text: Ref, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFGetTypeID(what: Ref) -> usize;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFDictionaryGetCount(dictionary: Ref) -> isize;
    fn CFDictionaryGetKeysAndValues(dictionary: Ref, keys: *mut Ref, values: *mut Ref);
}

/// A function macOS has but does not tell about.
fn private(name: &CStr) -> Option<*mut c_void> {
    // SAFETY: only looks for a name.
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    (!found.is_null()).then_some(found)
}

fn active() -> Vec<u32> {
    let (mut ids, mut count) = ([0; 32], 0);
    // SAFETY: the list is as long as told.
    if unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &raw mut count) } != 0 {
        return Vec::new();
    }
    ids[..count as usize].to_vec()
}

fn area(id: u32) -> Area {
    // SAFETY: a plain question.
    let bounds = unsafe { CGDisplayBounds(id) };
    Area { x: bounds.x as i32, y: bounds.y as i32, width: bounds.width as i32, height: bounds.height as i32 }
}

pub fn main_area() -> Area {
    // SAFETY: a plain question.
    area(unsafe { CGMainDisplayID() })
}

/// The most pixels it can have, not the points programs draw in.
fn pixels(id: u32) -> (u32, u32) {
    // SAFETY: the list is checked and freed, and read where it has something.
    unsafe {
        let modes = CGDisplayCopyAllDisplayModes(id, ptr::null());
        if modes.is_null() {
            return (0, 0);
        }
        let sizes = (0..CFArrayGetCount(modes)).map(|at| {
            let mode = CFArrayGetValueAtIndex(modes, at);
            (CGDisplayModeGetPixelWidth(mode) as u32, CGDisplayModeGetPixelHeight(mode) as u32)
        });
        let most = sizes.max().unwrap_or_default();
        CFRelease(modes);
        most
    }
}

/// The name the monitor has for itself.
fn own_name(id: u32) -> Option<String> {
    let ask = private(c"CoreDisplay_DisplayCreateInfoDictionary")?;
    // SAFETY: the function has this shape; all that is made is freed, and what
    // is found inside is checked for what it is.
    unsafe {
        let ask: unsafe extern "C" fn(u32) -> Ref = std::mem::transmute(ask);
        let about = ask(id);
        if about.is_null() {
            return None;
        }
        let key = CFStringCreateWithCString(ptr::null(), c"DisplayProductName".as_ptr(), UTF8);
        let names = CFDictionaryGetValue(about, key);
        let mut name = None;
        if !names.is_null() && CFGetTypeID(names) == CFDictionaryGetTypeID() {
            let mut values = vec![ptr::null(); CFDictionaryGetCount(names) as usize];
            CFDictionaryGetKeysAndValues(names, ptr::null_mut(), values.as_mut_ptr());
            name = values.into_iter().find(|v| CFGetTypeID(*v) == CFStringGetTypeID()).and_then(|text| {
                let mut buffer = [0; 256];
                (CFStringGetCString(text, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) != 0).then(|| CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned())
            });
        }
        CFRelease(key);
        CFRelease(about);
        name.filter(|n| !n.is_empty())
    }
}

fn describe(id: u32) -> Monitor {
    // SAFETY: plain questions.
    let (built_in, primary, what) = unsafe { (CGDisplayIsBuiltin(id) != 0, CGDisplayIsMain(id) != 0, (CGDisplayVendorNumber(id), CGDisplayModelNumber(id), CGDisplaySerialNumber(id))) };
    let name = own_name(id).unwrap_or_else(|| if built_in { "Built-in Display".into() } else { format!("Display {id}") });
    Monitor { id: id.to_string(), name, on: true, primary, ours: what == OURS, output: id.to_string(), area: area(id), size: pixels(id) }
}

/// All or nothing.
fn change(what: &str, apply: impl FnOnce(Ref) -> i32) -> Result<()> {
    let failed = |code: i32| ScreenError::from(what, format!("macOS says {code}"));
    let mut change = ptr::null();
    // SAFETY: a change is begun and ended here, and used only between.
    unsafe {
        match CGBeginDisplayConfiguration(&raw mut change) {
            0 => {}
            code => return Err(failed(code)),
        }
        match apply(change) {
            0 => {}
            code => {
                CGCancelDisplayConfiguration(change);
                return Err(failed(code));
            }
        }
        match CGCompleteDisplayConfiguration(change, SESSION) {
            0 => Ok(()),
            code => Err(failed(code)),
        }
    }
}

fn enable(id: u32, on: bool) -> Result<()> {
    let enable = private(c"CGSConfigureDisplayEnabled").ok_or(ScreenError::Unsupported)?;
    // SAFETY: the function has this shape.
    let enable: unsafe extern "C" fn(Ref, u32, bool) -> i32 = unsafe { std::mem::transmute(enable) };
    // SAFETY: the change is open while this runs.
    change("the monitor was not switched", |change| unsafe { enable(change, id, on) })
}

/// A monitor that is off.
#[derive(Clone, Serialize, Deserialize)]
struct Off {
    id: String,
    name: String,
}

pub struct System {
    off: PathBuf,
}

impl Default for System {
    fn default() -> Self {
        Self { off: std::env::home_dir().unwrap_or_default().join("Library/Application Support/usbridge-agent/displays_off.json") }
    }
}

impl System {
    /// What was switched on by somebody else, or by logging in, is not off.
    fn off(&self) -> Vec<Off> {
        let known: Vec<Off> = fs::read(&self.off).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
        let on = active();
        known.into_iter().filter(|o| o.id.parse().is_ok_and(|id| !on.contains(&id))).collect()
    }

    fn remember(&self, off: &[Off]) {
        let written = serde_json::to_vec(off).map_err(std::io::Error::other).and_then(|text| {
            fs::create_dir_all(self.off.parent().expect("it has a folder"))?;
            fs::write(&self.off, text)
        });
        if let Err(error) = written {
            tracing::warn!(target: "screens", %error, "the monitors that are off may be forgotten");
        }
    }

    fn switch_on(&self, id: &str) -> Result<u32> {
        let number = id.parse().map_err(|_| ScreenError::NotFound)?;
        if active().contains(&number) {
            return Ok(number);
        }
        if !self.off().iter().any(|o| o.id == id) {
            return Err(ScreenError::NotFound);
        }
        enable(number, true)?;
        let until = Instant::now() + COMES_ON;
        while !active().contains(&number) {
            if Instant::now() > until {
                // Unplugged while it was off.
                return Err(ScreenError::NotFound);
            }
            sleep(Duration::from_millis(100));
        }
        self.remember(&self.off());
        Ok(number)
    }
}

impl Screens for System {
    fn list(&self) -> Result<Vec<Monitor>> {
        let off = self.off().into_iter().map(|o| Monitor { id: o.id, name: o.name, ..Monitor::default() });
        Ok(active().into_iter().map(describe).chain(off).collect())
    }

    fn set_on(&self, id: &str, on: bool) -> Result<()> {
        if on {
            return self.switch_on(id).map(drop);
        }
        let number: u32 = id.parse().map_err(|_| ScreenError::NotFound)?;
        let all = active();
        if !all.contains(&number) {
            return Ok(());
        }
        if all.len() == 1 {
            return Err(ScreenError::LastOne);
        }
        // First the note: a monitor nobody knows of could not be switched on.
        let before = self.off();
        let mut off = before.clone();
        off.push(Off { id: id.to_owned(), name: describe(number).name });
        self.remember(&off);
        enable(number, false).inspect_err(|_| self.remember(&before))
    }

    /// The primary screen is the one at the beginning. All move along.
    fn make_primary(&self, id: &str) -> Result<()> {
        let first = area(self.switch_on(id)?);
        if (first.x, first.y) == (0, 0) {
            return Ok(());
        }
        change("the monitors were not moved", |change| {
            active().into_iter().map(|id| {
                let Area { x, y, .. } = area(id);
                // SAFETY: the change is open while this runs.
                unsafe { CGConfigureDisplayOrigin(change, id, x - first.x, y - first.y) }
            }).find(|code| *code != 0).unwrap_or(0)
        })
    }

    fn picture(&self, _: Option<Area>) -> Result<Picture> {
        let main = active().into_iter().next().ok_or(ScreenError::NotFound)?;
        let file = std::env::temp_dir().join(format!("usbridge-screen-{}.png", std::process::id()));
        let answer = Command::new("screencapture").args(["-x", "-D", "1", "-t", "png"]).arg(&file).output();
        let png = fs::read(&file);
        let _ = fs::remove_file(&file);
        let failed = |why: String| ScreenError::from("macOS made no picture", why);
        let answer = answer.map_err(|e| failed(e.to_string()))?;
        let png = png.map_err(|_| failed(String::from_utf8_lossy(&answer.stderr).trim().to_owned()))?;
        let (width, height) = png::Decoder::new(&png[..]).read_info().map(|r| r.info().size()).unwrap_or_else(|_| pixels(main));
        Ok(Picture { width, height, png })
    }
}
