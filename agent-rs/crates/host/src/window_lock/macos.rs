//! macOS: taps see every event before the windows do. A real click carries
//! an event of its device, and a made up one names its program or has none.
//! The user allows the taps under "Accessibility".

use std::{cell::RefCell, ffi::{CStr, c_void}, ptr};

use objc2::{class, msg_send, runtime::AnyObject};
use objc2_foundation::{NSPoint, NSRect};

type Ref = *mut c_void;
type Seen = extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(at: u32, place: u32, options: u32, kinds: u64, seen: Seen, level: *mut c_void) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventGetUnflippedLocation(event: Ref) -> NSPoint;
    fn CFMachPortCreateRunLoopSource(allocator: *const c_void, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetMain() -> Ref;
    fn CFRunLoopAddSource(run_loop: Ref, source: Ref, mode: *const c_void);
    fn CFRunLoopRemoveSource(run_loop: Ref, source: Ref, mode: *const c_void);
    fn CFRelease(what: *const c_void);
    static kCFRunLoopCommonModes: *const c_void;
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

const HARDWARE: u32 = 0;
const SESSION: u32 = 1;
const PROGRAM: u32 = 41;
const SOURCE: u32 = 45;
const PRIVATE: i64 = -1;
const MINIMIZE: usize = 1;

/// Buttons going down and up, and the wheel. Movement gets through, or the
/// pointer could never leave.
const CLICKS: [u32; 7] = [1, 2, 3, 4, 25, 26, 22];
const KEYS: [u32; 3] = [10, 11, 12];
/// The system turned the tap off.
const OFF: [u32; 2] = [0xffff_fffe, 0xffff_ffff];

struct Tap {
    port: Ref,
    source: Ref,
}

thread_local! {
    /// Only for the thread of the window, which the events come to.
    static TAPS: RefCell<Vec<Tap>> = const { RefCell::new(Vec::new()) };
}

impl Tap {
    fn new(at: u32) -> Option<Self> {
        let kinds = CLICKS.into_iter().chain(KEYS).fold(0, |all, kind| all | 1 << kind);
        // SAFETY: `seen` has the signature the system asks for and lives as
        // long as the program. What is made here is checked, and freed when
        // the tap is dropped.
        unsafe {
            let port = CGEventTapCreate(at, 0, 0, kinds, seen, ptr::without_provenance_mut(at as usize));
            if port.is_null() {
                return None;
            }
            let source = CFMachPortCreateRunLoopSource(ptr::null(), port, 0);
            let tap = Self { port, source };
            if source.is_null() {
                return None;
            }
            CFRunLoopAddSource(CFRunLoopGetMain(), source, kCFRunLoopCommonModes);
            CGEventTapEnable(port, true);
            Some(tap)
        }
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: both are ours and used for the last time.
        unsafe {
            CGEventTapEnable(self.port, false);
            CFMachPortInvalidate(self.port);
            if !self.source.is_null() {
                CFRunLoopRemoveSource(CFRunLoopGetMain(), self.source, kCFRunLoopCommonModes);
                CFRelease(self.source);
            }
            CFRelease(self.port);
        }
    }
}

pub fn set(on: bool) {
    TAPS.with_borrow_mut(|taps| {
        if !on {
            taps.clear();
        } else if taps.is_empty() {
            // The second one alone sees the events of devices, but not
            // everything goes through it.
            let Some(session) = Tap::new(SESSION) else {
                tracing::warn!(target: "agent", "remote clicks cannot be kept out before the agent is allowed under Accessibility");
                return;
            };
            taps.push(session);
            taps.extend(Tap::new(HARDWARE));
        }
    });
}

extern "C" fn seen(_: Ref, kind: u32, event: Ref, level: *mut c_void) -> Ref {
    if OFF.contains(&kind) {
        TAPS.with_borrow(|taps| {
            for tap in taps {
                // SAFETY: the tap is there as long as it is in the list.
                unsafe { CGEventTapEnable(tap.port, true) };
            }
        });
        return event;
    }
    let kept_out = is_made_up(event, level as usize == HARDWARE as usize)
        && if CLICKS.contains(&kind) {
            // SAFETY: the system passes a valid event.
            is_ours(unsafe { CGEventGetUnflippedLocation(event) })
        } else {
            is_in_front()
        };
    if kept_out { ptr::null_mut() } else { event }
}

fn is_made_up(event: Ref, from_hardware: bool) -> bool {
    // SAFETY: the system passes a valid event.
    let field = |which| unsafe { CGEventGetIntegerValueField(event, which) };
    if field(PROGRAM) != 0 || field(SOURCE) == PRIVATE {
        return true;
    }
    from_hardware && device_event(event) == Some(false)
}

/// Whether a device sent it. `None` if this macOS does not tell.
fn device_event(event: Ref) -> Option<bool> {
    const NAME: &CStr = c"CGEventCopyIOHIDEvent";
    // SAFETY: the function has had this signature since it is there. What it
    // copies is ours to free.
    unsafe {
        let copy = libc::dlsym(libc::RTLD_DEFAULT, NAME.as_ptr());
        if copy.is_null() {
            return None;
        }
        let copy: unsafe extern "C" fn(Ref) -> Ref = std::mem::transmute(copy);
        let sent = copy(event);
        if !sent.is_null() {
            CFRelease(sent);
        }
        Some(!sent.is_null())
    }
}

fn application() -> *mut AnyObject {
    // SAFETY: the shared application is there as long as the program.
    unsafe { msg_send![class!(NSApplication), sharedApplication] }
}

fn is_in_front() -> bool {
    // SAFETY: takes nothing. Taps are heard on the main thread.
    unsafe { msg_send![application(), isActive] }
}

/// The topmost window there is the agent's, and it is not about to be put
/// away, which a remote user may do.
fn is_ours(at: NSPoint) -> bool {
    // SAFETY: on the main thread; each object is checked before it is asked,
    // and lives at least as long as this event.
    unsafe {
        let number: isize = msg_send![class!(NSWindow), windowNumberAtPoint: at, belowWindowWithWindowNumber: 0isize];
        let window: *mut AnyObject = msg_send![application(), windowWithWindowNumber: number];
        if window.is_null() {
            return false;
        }
        let button: *mut AnyObject = msg_send![window, standardWindowButton: MINIMIZE];
        if button.is_null() || msg_send![button, isHidden] {
            return true;
        }
        let size: NSRect = msg_send![button, bounds];
        let inside: NSRect = msg_send![button, convertRect: size, toView: ptr::null_mut::<AnyObject>()];
        let place: NSRect = msg_send![window, convertRectToScreen: inside];
        let (x, y) = (at.x - place.origin.x, at.y - place.origin.y);
        !(0.0..place.size.width).contains(&x) || !(0.0..place.size.height).contains(&y)
    }
}
