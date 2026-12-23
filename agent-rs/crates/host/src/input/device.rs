//! A device made up with uinput, which the system takes for a real one.

use std::{fs::{File, OpenOptions}, io::{self, Write}, os::fd::AsRawFd, thread::sleep, time::Duration};

use super::FAR;

pub const SYN: u16 = 0;
pub const KEY: u16 = 1;
pub const REL: u16 = 2;
pub const ABS: u16 = 3;
pub const WHEEL: u16 = 8;

const DEV_CREATE: libc::c_ulong = 0x5501;
const DEV_SETUP: libc::c_ulong = 0x405c_5503;
pub const ABS_SETUP: libc::c_ulong = 0x401c_5504;
pub const SET_EVENT: libc::c_ulong = 0x4004_5564;
pub const SET_KEY: libc::c_ulong = 0x4004_5565;
pub const SET_REL: libc::c_ulong = 0x4004_5566;
pub const SET_ABS: libc::c_ulong = 0x4004_5567;
pub const SET_PROPERTY: libc::c_ulong = 0x4004_556e;

/// The desktop needs a moment to notice a new device.
const NOTICED: Duration = Duration::from_millis(100);

pub struct Device(File);

fn check(result: libc::c_int) -> io::Result<()> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

impl Device {
    pub fn new(name: &str, product: u16, can: &[(libc::c_ulong, u16)]) -> io::Result<Self> {
        let file = OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();
        for (what, value) in can {
            // SAFETY: these take a plain number.
            check(unsafe { libc::ioctl(fd, *what as _, libc::c_int::from(*value)) })?;
        }
        if can.contains(&(SET_EVENT, ABS)) {
            for axis in [0u16, 1] {
                // struct uinput_abs_setup: code, padding, value, minimum, maximum…
                let setup: [i32; 7] = [axis.into(), 0, 0, FAR.into(), 0, 0, 0];
                // SAFETY: the kernel reads 28 bytes, which are there.
                check(unsafe { libc::ioctl(fd, ABS_SETUP as _, setup.as_ptr()) })?;
            }
        }
        // struct uinput_setup: bus, vendor, product, version, name, effects.
        let mut setup = [0u8; 92];
        for (place, value) in setup.chunks_exact_mut(2).zip([3, 0x1234, product, 1u16]) {
            place.copy_from_slice(&value.to_ne_bytes());
        }
        setup[8..8 + name.len()].copy_from_slice(name.as_bytes());
        // SAFETY: the kernel reads 92 bytes, which are there.
        check(unsafe { libc::ioctl(fd, DEV_SETUP as _, setup.as_ptr()) })?;
        // SAFETY: takes nothing.
        check(unsafe { libc::ioctl(fd, DEV_CREATE as _) })?;
        sleep(NOTICED);
        Ok(Self(file))
    }

    /// One that can move and point. `more` are its buttons and wheels.
    pub fn mouse(name: &str, product: u16, more: &[(libc::c_ulong, u16)]) -> io::Result<Self> {
        let can = [(SET_EVENT, KEY), (SET_EVENT, REL), (SET_EVENT, ABS), (SET_REL, 0), (SET_REL, 1), (SET_ABS, 0), (SET_ABS, 1), (SET_PROPERTY, 0)];
        Self::new(name, product, &[&can[..], more].concat())
    }

    /// Events that belong together.
    pub fn send(&mut self, events: &[(u16, u16, i32)]) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(24 * (events.len() + 1));
        for (kind, code, value) in events.iter().copied().chain([(SYN, 0, 0)]) {
            // struct input_event; the kernel puts in the time itself.
            bytes.extend([0; size_of::<libc::timeval>()]);
            bytes.extend(kind.to_ne_bytes());
            bytes.extend(code.to_ne_bytes());
            bytes.extend(value.to_ne_bytes());
        }
        self.0.write_all(&bytes)
    }
}
