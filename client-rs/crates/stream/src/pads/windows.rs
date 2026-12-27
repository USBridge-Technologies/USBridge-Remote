//! Pads like the one of an Xbox through XInput, which has their triggers
//! apart, and all others through WinMM, read as SDL's database says.

use std::{ffi::c_void, mem::{size_of, transmute, zeroed}, sync::OnceLock, time::Duration};

use windows_sys::{Win32::{Media::Multimedia::{JOYCAPSW, JOYINFOEX, joyGetDevCapsW, joyGetNumDevs, joyGetPosEx}, System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW}}, core::w};

use super::{Pad, State, sdl::{Mapping, Raw}};

/// As often as the pad the host makes is asked.
pub const POLL: Duration = Duration::from_millis(4);
const SLOTS: u32 = 4;
/// The name of the driver, which WinMM has for nearly every pad.
const NO_NAME: &str = "PC-joystick driver";
const HAT_CENTERED: u32 = 0xFFFF;
/// mmsystem.h: all axes, the hat and the buttons.
const JOY_RETURNALL: u32 = 0xFF;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Buttons {
    buttons: u16,
    triggers: [u8; 2],
    left: [i16; 2],
    right: [i16; 2],
}

#[repr(C)]
#[derive(Default)]
struct Packet {
    number: u32,
    pad: Buttons,
}

#[repr(C)]
#[derive(Default)]
struct Capabilities {
    kind: [u8; 2],
    flags: u16,
    pad: Buttons,
    motors: [u16; 2],
    vendor: u16,
    product: u16,
    revision: u16,
    reserved: u32,
}

struct XInput {
    state: unsafe extern "system" fn(u32, *mut Packet) -> u32,
    motors: unsafe extern "system" fn(u32, *const [u16; 2]) -> u32,
    capabilities: Option<unsafe extern "system" fn(u32, u32, u32, *mut Capabilities) -> u32>,
}

impl XInput {
    fn get() -> Option<&'static Self> {
        static LOADED: OnceLock<Option<XInput>> = OnceLock::new();
        LOADED.get_or_init(|| {
            // SAFETY: the types are those of the library, by name and by number.
            unsafe {
                let library = LoadLibraryExW(w!("xinput1_4.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
                if library.is_null() {
                    return None;
                }
                let numbered = |number: usize| GetProcAddress(library, number as *const u8);
                // 100 has the Guide button, which the one with a name leaves out.
                let state = numbered(100).or_else(|| GetProcAddress(library, c"XInputGetState".as_ptr().cast()))?;
                let motors = GetProcAddress(library, c"XInputSetState".as_ptr().cast())?;
                Some(XInput { state: transmute(state), motors: transmute(motors), capabilities: numbered(108).map(|f| transmute(f)) })
            }
        }).as_ref()
    }

    fn read(&self, slot: u32) -> Option<State> {
        let mut packet = Packet::default();
        // SAFETY: it fills the packet.
        let result = unsafe { (self.state)(slot, &mut packet) };
        let Buttons { buttons, triggers, left, right } = packet.pad;
        (result == 0).then_some(State { buttons: buttons.into(), triggers, left, right })
    }

    fn ids(&self, slot: u32) -> Option<(u16, u16)> {
        let mut found = Capabilities::default();
        // SAFETY: it fills them; the 1 is the version it wants to hear.
        let result = unsafe { self.capabilities?(1, slot, 0, &mut found) };
        (result == 0).then_some((found.vendor, found.product))
    }
}

fn abilities(number: u32) -> Option<JOYCAPSW> {
    // SAFETY: a plain struct, which it fills.
    unsafe {
        let mut caps: JOYCAPSW = zeroed();
        (joyGetDevCapsW(number as usize, &mut caps, size_of::<JOYCAPSW>() as u32) == 0).then_some(caps)
    }
}

fn position(number: u32) -> Option<JOYINFOEX> {
    // SAFETY: as above.
    unsafe {
        let mut info: JOYINFOEX = zeroed();
        info.dwSize = size_of::<JOYINFOEX>() as u32;
        info.dwFlags = JOY_RETURNALL;
        (joyGetPosEx(number, &mut info) == 0).then_some(info)
    }
}

fn name(caps: &JOYCAPSW, number: u32) -> String {
    let text = caps.szPname;
    let text = String::from_utf16_lossy(text.split(|c| *c == 0).next().unwrap_or_default());
    match Mapping::known(caps.wMid, caps.wPid) {
        Some(known) if text.contains(NO_NAME) && !known.name.is_empty() => known.name,
        _ if text.is_empty() => format!("Gamepad {}", number + 1),
        _ => text,
    }
}

fn hex(id: u16) -> String {
    format!("{id:#06x}")
}

/// A pad XInput has is in the other list as well, where its name is.
fn merged(xinput: Vec<Pad>, mut others: Vec<Pad>) -> Vec<Pad> {
    let mut all = Vec::new();
    for (index, mut pad) in xinput.into_iter().enumerate() {
        let twin = others.iter().position(|o| !pad.vendor.is_empty() && (&o.vendor, &o.product) == (&pad.vendor, &pad.product));
        pad.name = twin.map(|t| others.remove(t).name).filter(|n| !n.contains(NO_NAME)).unwrap_or_else(|| format!("Xbox Controller {}", index + 1));
        all.push(pad);
    }
    all.extend(others);
    all
}

pub fn list() -> Vec<Pad> {
    let xinput = XInput::get().into_iter().flat_map(|x| (0..SLOTS).filter(|s| x.read(*s).is_some()).map(|slot| {
        let (vendor, product) = x.ids(slot).map(|(v, p)| (hex(v), hex(p))).unwrap_or_default();
        Pad { id: format!("xinput:{slot}"), name: String::new(), vendor, product }
    }));
    // SAFETY: asks for a number.
    let others = (0..unsafe { joyGetNumDevs() }).filter_map(|number| {
        position(number)?;
        let caps = abilities(number)?;
        Some(Pad { id: format!("winmm:{number}"), name: name(&caps, number), vendor: hex(caps.wMid), product: hex(caps.wPid) })
    });
    merged(xinput.collect(), others.collect())
}

/// From -1 to 1 in its range, which some drivers give the wrong way round.
fn unit(value: u32, (from, to): (u32, u32)) -> f64 {
    let (from, to) = (f64::from(from.min(to)), f64::from(from.max(to)));
    if from == to { 0.0 } else { ((f64::from(value) - from) / (to - from) * 2.0 - 1.0).clamp(-1.0, 1.0) }
}

/// What reads the pad anew each time, and `None` once it is gone.
pub fn open(id: &str) -> Option<Box<dyn FnMut() -> Option<State> + Send>> {
    let (api, number) = id.split_once(':')?;
    let number: u32 = number.parse().ok()?;
    if api == "xinput" {
        let xinput = XInput::get()?;
        xinput.read(number)?;
        return Some(Box::new(move || xinput.read(number)));
    }
    position(number)?;
    let caps = abilities(number)?;
    let mapping = Mapping::known(caps.wMid, caps.wPid).unwrap_or_else(Mapping::usual);
    let ranges = [(caps.wXmin, caps.wXmax), (caps.wYmin, caps.wYmax), (caps.wZmin, caps.wZmax), (caps.wRmin, caps.wRmax), (caps.wUmin, caps.wUmax), (caps.wVmin, caps.wVmax)];
    Some(Box::new(move || {
        let info = position(number)?;
        let at = [info.dwXpos, info.dwYpos, info.dwZpos, info.dwRpos, info.dwUpos, info.dwVpos];
        let hat = info.dwPOV;
        let raw = Raw { axes: std::array::from_fn(|i| unit(at[i], ranges[i])), buttons: info.dwButtons, hat: (hat != HAT_CENTERED).then_some(hat) };
        Some(mapping.state(&raw))
    }))
}

pub fn rumble(id: &str, low: u16, high: u16) {
    if let (Some(slot), Some(xinput)) = (id.strip_prefix("xinput:").and_then(|n| n.parse().ok()), XInput::get()) {
        // SAFETY: reads the two numbers.
        unsafe { (xinput.motors)(slot, &[low, high]) };
    }
}

const _: () = assert!(size_of::<Packet>() == 16 && size_of::<Capabilities>() == 32 && size_of::<*const c_void>() == 8);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_in_both_lists_is_shown_once() {
        let pad = |id: &str, name: &str, product: &str| Pad { id: id.into(), name: name.into(), vendor: "0x045e".into(), product: product.into() };
        let all = merged(vec![pad("xinput:0", "", "1"), pad("xinput:1", "", "9")], vec![pad("winmm:0", "Other", "2"), pad("winmm:1", "Xbox 360 Controller", "1")]);
        let names: Vec<_> = all.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect();
        assert_eq!(names, [("xinput:0", "Xbox 360 Controller"), ("xinput:1", "Xbox Controller 2"), ("winmm:0", "Other")]);
    }

    #[test]
    fn a_range_may_be_the_wrong_way_round() {
        assert_eq!([unit(0, (0, 65535)), unit(65535, (65535, 0)), unit(5, (5, 5))], [-1.0, 1.0, 0.0]);
    }

    #[test]
    fn the_system_can_be_asked() {
        list();
        assert!(open("xinput:77").is_none() && open("nonsense").is_none());
    }
}
