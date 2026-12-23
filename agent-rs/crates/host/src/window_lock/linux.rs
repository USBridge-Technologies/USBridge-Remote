//! Linux cannot tell made up input from real one, but the devices a streamer
//! makes have known names. While they could reach the window, only this
//! program hears them, and passes on what moves the pointer, or it could
//! never leave.

use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    sync::{Arc, Mutex, PoisonError, atomic::{AtomicBool, Ordering::Relaxed}},
    thread::{JoinHandle, sleep},
    time::{Duration, Instant},
};

use crate::input::{FAR, device::{ABS, Device, REL, SET_KEY, SYN}};

const RELAY: &str = "usbridge-window-lock";
const LOOK: Duration = Duration::from_millis(20);
const LOOK_FOR_DEVICES: Duration = Duration::from_secs(2);

const GRAB: libc::c_ulong = 0x4004_4590;
/// Which of 768 keys are down.
const KEYS_DOWN: libc::c_ulong = 0x8060_4518;
/// The range of the first axis.
const RANGE: libc::c_ulong = 0x8018_4540;

static OVER: AtomicBool = AtomicBool::new(false);
static FOCUSED: AtomicBool = AtomicBool::new(false);
static FILTER: Mutex<Option<(Arc<AtomicBool>, JoinHandle<()>)>> = Mutex::new(None);

pub fn under_pointer(is: bool) {
    OVER.store(is, Relaxed);
}

pub fn focused(is: bool) {
    FOCUSED.store(is, Relaxed);
}

pub fn set(on: bool) {
    let mut filter = FILTER.lock().unwrap_or_else(PoisonError::into_inner);
    if on && filter.is_none() {
        let stop = Arc::new(AtomicBool::new(false));
        let until = stop.clone();
        *filter = Some((stop, std::thread::spawn(move || run(&until))));
    } else if !on && let Some((stop, thread)) = filter.take() {
        stop.store(true, Relaxed);
        let _ = thread.join();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Made {
    path: String,
    /// It moves the pointer, so it reaches only what is under it.
    points: bool,
}

/// The devices of streamers in `/proc/bus/input/devices`.
fn made_up(devices: &str) -> Vec<Made> {
    const NAMES: [&str; 8] = ["mouse passthrough", "keyboard passthrough", "touch passthrough", "pen passthrough", "usbridge-mouse", "usbridge-keyboard", "usbridge-streamer", "gamestream-server"];
    devices.split("\n\n").filter_map(|device| {
        let line = |start: &str| device.lines().find_map(|l| l.strip_prefix(start)).unwrap_or_default();
        let name = line("N: Name=").trim_matches('"').to_lowercase();
        let id = line("I: ").to_lowercase();
        let known = NAMES.iter().any(|n| name.contains(n)) || name == "gamestream" || (id.contains("vendor=beef") && id.contains("product=dead"));
        let event = line("H: Handlers=").split_whitespace().find(|h| h.starts_with("event"))?;
        let kinds = u32::from_str_radix(line("B: EV=").trim(), 16).unwrap_or_default();
        (known && !name.contains(RELAY)).then(|| Made { path: format!("/dev/input/{event}"), points: kinds & (1 << REL | 1 << ABS) != 0 })
    }).collect()
}

struct Taken {
    made: Made,
    file: File,
    is_ours: bool,
    /// Of the two axes, to bring them to the relay's.
    ranges: [(i32, i32); 2],
}

impl Taken {
    fn open(made: Made) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(&made.path)?;
        let ranges = [0, 1].map(|axis| {
            // struct input_absinfo: value, minimum, maximum, fuzz, flat, resolution.
            let mut about = [0i32; 6];
            // SAFETY: the kernel writes 24 bytes, which are there.
            let known = unsafe { libc::ioctl(file.as_raw_fd(), (RANGE + axis) as _, about.as_mut_ptr()) } >= 0;
            if known { (about[1], about[2]) } else { (0, 0) }
        });
        Ok(Self { made, file, is_ours: false, ranges })
    }

    /// Whoever saw a key go down has to see it come up again.
    fn is_held(&self) -> bool {
        let mut keys = [0u8; 96];
        // SAFETY: the kernel writes 96 bytes, which are there.
        let known = unsafe { libc::ioctl(self.file.as_raw_fd(), KEYS_DOWN as _, keys.as_mut_ptr()) } >= 0;
        !known || keys.iter().any(|k| *k != 0)
    }

    fn take(&mut self, wanted: bool) {
        if wanted == self.is_ours || (wanted && self.is_held()) {
            return;
        }
        if wanted {
            // What everybody has seen already.
            let _ = self.read();
        }
        // SAFETY: takes a plain number.
        let done = unsafe { libc::ioctl(self.file.as_raw_fd(), GRAB as _, libc::c_int::from(wanted)) } >= 0;
        self.is_ours = wanted && done;
    }

    /// Everything that has happened, until there is no more.
    fn read(&mut self) -> Vec<(u16, u16, i32)> {
        const TIME: usize = size_of::<libc::timeval>();
        const EVENT: usize = TIME + 8;
        let (mut all, mut bytes) = (Vec::new(), [0u8; EVENT * 64]);
        while let Ok(length @ 1..) = self.file.read(&mut bytes) {
            all.extend(bytes[..length].chunks_exact(EVENT).map(|event| {
                let part = |at: usize| u16::from_ne_bytes([event[TIME + at], event[TIME + at + 1]]);
                (part(0), part(2), i32::from_ne_bytes([event[TIME + 4], event[TIME + 5], event[TIME + 6], event[TIME + 7]]))
            }));
        }
        all
    }
}

/// Only what moves the pointer, as the relay says it.
fn moves(events: &[(u16, u16, i32)], ranges: [(i32, i32); 2]) -> Vec<(u16, u16, i32)> {
    let mut moves: Vec<_> = events.iter().filter_map(|&(kind, code, value)| match (kind, code) {
        (SYN, 0) | (REL, 0 | 1) => Some((kind, code, value)),
        (ABS, 0 | 1) => {
            let (low, high) = ranges[usize::from(code)];
            let part = i64::from(value - low) * i64::from(FAR) / i64::from(high - low).max(1);
            Some((kind, code, part.clamp(0, FAR.into()) as i32))
        }
        _ => None,
    }).collect();
    moves.dedup_by(|a, b| a.0 == SYN && b.0 == SYN);
    if moves.iter().all(|m| m.0 == SYN) { Vec::new() } else { moves }
}

fn run(stop: &AtomicBool) {
    let mut relay = None;
    let mut devices: Vec<Taken> = Vec::new();
    let mut refused = HashSet::new();
    let mut looked: Option<Instant> = None;
    while !stop.load(Relaxed) {
        if looked.is_none_or(|l| l.elapsed() > LOOK_FOR_DEVICES) {
            looked = Some(Instant::now());
            let there = made_up(&fs::read_to_string("/proc/bus/input/devices").unwrap_or_default());
            devices.retain(|d| there.contains(&d.made));
            for made in there {
                if devices.iter().any(|d| d.made == made) {
                    continue;
                }
                match Taken::open(made.clone()) {
                    Ok(device) => devices.push(device),
                    Err(error) => {
                        if refused.insert(made.path.clone()) {
                            tracing::warn!(target: "agent", %error, device = made.path, "remote input cannot be kept out");
                        }
                    }
                }
            }
        }
        let (over, focused) = (OVER.load(Relaxed), FOCUSED.load(Relaxed));
        if relay.is_none() && over && devices.iter().any(|d| d.made.points) {
            relay = Some(make_relay().inspect_err(|error| tracing::warn!(target: "agent", %error, "remote clicks cannot be kept out")));
        }
        for device in &mut devices {
            // Without the relay the pointer would be stuck.
            let wanted = if device.made.points { over && matches!(relay, Some(Ok(_))) } else { over || focused };
            device.take(wanted);
        }
        wait_for(&devices);
        for device in devices.iter_mut().filter(|d| d.is_ours) {
            let moves = moves(&device.read(), device.ranges);
            if !moves.is_empty() && let Some(Ok(to)) = &mut relay && let Err(error) = to.send(&moves) {
                tracing::warn!(target: "agent", %error, "the pointer is let go");
                relay = Some(Err(error));
                break;
            }
        }
    }
    // Closing a device gives it back.
}

fn wait_for(devices: &[Taken]) {
    let mut files: Vec<_> = devices.iter().filter(|d| d.is_ours).map(|d| libc::pollfd { fd: d.file.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
    if files.is_empty() {
        return sleep(LOOK);
    }
    // SAFETY: the list is as long as said.
    unsafe { libc::poll(files.as_mut_ptr(), files.len() as _, LOOK.as_millis() as _) };
    if files.iter().any(|f| f.revents & !libc::POLLIN != 0) {
        // A device that is gone would answer at once, forever.
        sleep(LOOK);
    }
}

/// With a button, or desktops do not take it for a mouse.
fn make_relay() -> io::Result<Device> {
    Device::mouse(RELAY, 0x10c4, &[(SET_KEY, 0x110)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::device::KEY;

    #[test]
    fn knows_the_devices_of_streamers() {
        let devices = "I: Bus=0003 Vendor=046d Product=c077 Version=0111\nN: Name=\"Logitech USB Optical Mouse\"\nH: Handlers=mouse0 event3 \nB: EV=17\n\n\
            I: Bus=0003 Vendor=beef Product=dead Version=0111\nN: Name=\"Mouse passthrough (absolute)\"\nH: Handlers=mouse1 event20 \nB: EV=b\n\n\
            I: Bus=0003 Vendor=beef Product=dead Version=0111\nN: Name=\"Keyboard passthrough\"\nH: Handlers=sysrq kbd event21 \nB: EV=3\n\n\
            I: Bus=0003 Vendor=1234 Product=10c4 Version=0001\nN: Name=\"usbridge-window-lock\"\nH: Handlers=mouse2 event22 \nB: EV=f\n";
        assert_eq!(made_up(devices), [Made { path: "/dev/input/event20".into(), points: true }, Made { path: "/dev/input/event21".into(), points: false }]);
    }

    #[test]
    fn only_movement_gets_through() {
        let ranges = [(0, 19200), (0, 12000)];
        let far = i32::from(FAR);
        assert_eq!(moves(&[(ABS, 0, 19200), (ABS, 1, 0), (KEY, 0x110, 1), (SYN, 0, 0)], ranges), [(ABS, 0, far), (ABS, 1, 0), (SYN, 0, 0)]);
        assert_eq!(moves(&[(REL, 0, -3), (SYN, 0, 0), (REL, 8, 1), (SYN, 0, 0)], ranges), [(REL, 0, -3), (SYN, 0, 0)]);
        assert_eq!(moves(&[(KEY, 30, 1), (SYN, 0, 0)], ranges), []);
    }

    #[test]
    fn turns_on_and_off() {
        set(true);
        set(true);
        set(false);
        assert!(FILTER.lock().unwrap().is_none());
    }
}
