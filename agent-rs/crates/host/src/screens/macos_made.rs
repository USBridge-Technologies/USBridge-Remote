//! macOS: a private part of CoreGraphics makes a monitor that lives as long
//! as the program that made it.

use std::sync::{Mutex, PoisonError};

use objc2::{msg_send, rc::{Allocated, Retained}, runtime::{AnyClass, AnyObject, Bool}};
use objc2_foundation::{NSArray, NSSize, NSString};

use super::*;
use crate::screens::made::{Changes, Maker, Named, Placed, Shape};

const NAME: &str = "USBridge Virtual Display";
/// Rates to try if macOS does not take the wanted one.
const RATES: [u32; 6] = [1000, 480, 240, 144, 120, 60];

struct Made {
    /// The monitor goes when this does.
    _keeps: Retained<AnyObject>,
    id: u32,
}

// SAFETY: only held and let go, under a lock.
unsafe impl Send for Made {}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

#[link(name = "System", kind = "dylib")]
unsafe extern "C" {
    fn dispatch_get_global_queue(quality: isize, flags: usize) -> *mut AnyObject;
}

fn made() -> Option<u32> {
    MADE.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|m| m.id)
}

fn blank(class: &std::ffi::CStr) -> Option<Allocated<AnyObject>> {
    // SAFETY: every class can make an object that is not set up yet.
    AnyClass::get(class).map(|class| unsafe { msg_send![class, alloc] })
}

fn make(shape: Shape) -> Option<(Made, Shape)> {
    let Shape { width, height, hz } = shape;
    // SAFETY: these are the messages the classes have had since macOS 11;
    // without the classes nothing is sent.
    unsafe {
        let about: Retained<AnyObject> = msg_send![blank(c"CGVirtualDisplayDescriptor")?, init];
        let millimeters = |pixels: u32| f64::from(pixels) * 25.4 / 109.0;
        let () = msg_send![&about, setQueue: dispatch_get_global_queue(0, 0)];
        let () = msg_send![&about, setName: &*NSString::from_str(NAME)];
        let () = msg_send![&about, setMaxPixelsWide: width];
        let () = msg_send![&about, setMaxPixelsHigh: height];
        let () = msg_send![&about, setSizeInMillimeters: NSSize::new(millimeters(width), millimeters(height))];
        let () = msg_send![&about, setVendorID: OURS.0];
        let () = msg_send![&about, setProductID: OURS.1];
        let () = msg_send![&about, setSerialNum: OURS.2];
        let display: Option<Retained<AnyObject>> = msg_send![blank(c"CGVirtualDisplay")?, initWithDescriptor: &*about];
        let display = display?;
        let rate = std::iter::once(hz).chain(RATES.into_iter().filter(|r| *r < hz)).find(|rate| {
            let (Some(mode), Some(settings)) = (blank(c"CGVirtualDisplayMode"), blank(c"CGVirtualDisplaySettings")) else { return false };
            let mode: Retained<AnyObject> = msg_send![mode, initWithWidth: width, height: height, refreshRate: f64::from(*rate)];
            let settings: Retained<AnyObject> = msg_send![settings, init];
            let () = msg_send![&settings, setHiDPI: 0u32];
            let () = msg_send![&settings, setModes: &*NSArray::from_retained_slice(&[mode])];
            let taken: Bool = msg_send![&display, applySettings: &*settings];
            taken.as_bool()
        })?;
        let id: u32 = msg_send![&display, displayID];
        Some((Made { _keeps: display, id }, Shape { hz: rate, ..shape }))
    }
}

fn wait(id: u32, there: bool) -> bool {
    let until = Instant::now() + COMES_ON;
    while active().contains(&id) != there {
        if Instant::now() > until {
            return false;
        }
        sleep(Duration::from_millis(100));
    }
    true
}

/// To the right of all others; macOS likes to mirror a new one.
fn place(id: u32) -> Result<()> {
    let others: Vec<Area> = active().into_iter().filter(|a| *a != id).map(area).collect();
    let right = others.iter().map(|a| a.x + a.width).max().unwrap_or(0);
    change("the virtual monitor was not placed", |change| {
        // SAFETY: the change is open while this runs.
        unsafe {
            match CGConfigureDisplayMirrorOfDisplay(change, id, 0) {
                0 => CGConfigureDisplayOrigin(change, id, right, main_area().y),
                code => code,
            }
        }
    })
}

impl Maker for System {
    fn can_make(&self) -> bool {
        AnyClass::get(c"CGVirtualDisplay").is_some()
    }

    /// Its number is new each time, but not what it says it is.
    fn named(&self) -> Result<Named> {
        Ok(Named { output: format!("{:04x}:{:04x}:{:08x}", OURS.0, OURS.1, OURS.2), name: NAME.into(), card: String::new() })
    }

    fn attach(&self, shape: Shape, primary: bool, alone: bool, changes: &mut Changes) -> Result<()> {
        let mut held = MADE.lock().unwrap_or_else(PoisonError::into_inner);
        *held = None;
        let (new, shape) = make(shape).ok_or(ScreenError::Failed("macOS made no virtual monitor".into()))?;
        let id = new.id;
        *held = Some(new);
        drop(held);
        let Named { output, name, .. } = self.named()?;
        *changes = Changes { gdi_name: output, friendly_name: name, device_path: id.to_string(), mode: shape, ..Changes::default() };
        if !wait(id, true) {
            return Err(ScreenError::Failed("the virtual monitor did not show up on the desktop".into()));
        }
        place(id)?;
        if primary {
            self.set_made_primary(true, changes)?;
        }
        if alone { self.leave_alone(changes) } else { Ok(()) }
    }

    fn set_made_primary(&self, on: bool, changes: &mut Changes) -> Result<()> {
        let all = self.list()?;
        if on {
            let id = made().ok_or(ScreenError::NotFound)?;
            if changes.layout.is_empty() {
                changes.layout.extend(all.iter().find(|m| m.primary && !m.ours).map(|m| Placed { name: m.id.clone(), ..Placed::default() }));
            }
            return self.make_primary(&id.to_string());
        }
        let before = std::mem::take(&mut changes.layout);
        let real = || all.iter().filter(|m| m.on && !m.ours);
        let known = before.first().and_then(|p| real().find(|m| m.id == p.name));
        match known.or_else(|| real().find(|m| m.primary)).or_else(|| real().next()) {
            Some(monitor) => self.make_primary(&monitor.id),
            None => Ok(()),
        }
    }

    fn leave_alone(&self, changes: &mut Changes) -> Result<()> {
        let all = self.list()?;
        if !all.iter().any(|m| m.on && m.ours) {
            return Ok(());
        }
        for monitor in all.iter().filter(|m| m.on && !m.ours) {
            if !changes.topology.split(',').any(|id| id == monitor.id) {
                changes.topology += &format!("{},", monitor.id);
            }
            self.set_on(&monitor.id, false)?;
        }
        Ok(())
    }

    fn bring_back(&self, changes: &mut Changes) -> Result<()> {
        std::mem::take(&mut changes.topology).split_terminator(',').map(|id| match self.set_on(id, true) {
            // Unplugged since.
            Err(ScreenError::NotFound) => Ok(()),
            done => done,
        }).fold(Ok(()), Result::and)
    }

    fn undo(&self, mut changes: Changes) -> Result<()> {
        // Whatever goes wrong, the virtual one has to go.
        let back = self.bring_back(&mut changes);
        let primary = self.set_made_primary(false, &mut changes);
        let gone = MADE.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(Made { id, _keeps }) = gone {
            drop(_keeps);
            wait(id, false);
        }
        back.and(primary)
    }
}
