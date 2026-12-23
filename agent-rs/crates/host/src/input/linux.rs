//! Linux: a keyboard and a mouse made up with uinput. It works on Wayland and
//! X11 alike, but the user must be allowed to use `/dev/uinput`.

use std::{fs::{File, OpenOptions}, io::{self, Write}, os::fd::AsRawFd, thread::sleep, time::{Duration, Instant}};

use super::{Area, Button, FAR, Hand, Key, find, keys::KEYS};

const SYN: u16 = 0;
const KEY: u16 = 1;
const REL: u16 = 2;
const ABS: u16 = 3;
const WHEEL: u16 = 8;

const DEV_CREATE: libc::c_ulong = 0x5501;
const DEV_SETUP: libc::c_ulong = 0x405c_5503;
const ABS_SETUP: libc::c_ulong = 0x401c_5504;
const SET_EVENT: libc::c_ulong = 0x4004_5564;
const SET_KEY: libc::c_ulong = 0x4004_5565;
const SET_REL: libc::c_ulong = 0x4004_5566;
const SET_ABS: libc::c_ulong = 0x4004_5567;
const SET_PROPERTY: libc::c_ulong = 0x4004_556e;

const LEFT_SHIFT: u8 = 225;
/// The desktop needs a moment to notice a new device.
const NOTICED: Duration = Duration::from_millis(100);
const TRY_AGAIN: Duration = Duration::from_secs(3);

struct Device(File);

fn check(result: libc::c_int) -> io::Result<()> {
    if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

impl Device {
    fn new(name: &str, product: u16, can: &[(libc::c_ulong, u16)]) -> io::Result<Self> {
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

    /// Events that belong together.
    fn send(&mut self, events: &[(u16, u16, i32)]) -> io::Result<()> {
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

#[derive(Default)]
pub struct System {
    devices: Option<(Device, Device)>,
    tried: Option<Instant>,
}

impl System {
    /// The keyboard and the mouse. The user may allow it at any time.
    fn devices(&mut self) -> io::Result<&mut (Device, Device)> {
        if self.devices.is_none() {
            if self.tried.is_some_and(|t| t.elapsed() < TRY_AGAIN) {
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, "this user may not use /dev/uinput"));
            }
            self.tried = Some(Instant::now());
            let keys: Vec<_> = [(SET_EVENT, KEY)].into_iter().chain(KEYS.iter().map(|k| (SET_KEY, k.linux))).collect();
            let keyboard = Device::new("usbridge-keyboard", 0x5679, &keys)?;
            let buttons = Button::ALL.map(|b| (SET_KEY, code(b)));
            let mouse = [(SET_EVENT, KEY), (SET_EVENT, REL), (SET_EVENT, ABS), (SET_REL, 0), (SET_REL, 1), (SET_REL, WHEEL), (SET_ABS, 0), (SET_ABS, 1), (SET_PROPERTY, 0)];
            let mouse = Device::new("usbridge-mouse", 0x5678, &[&mouse[..], &buttons].concat())?;
            self.devices = Some((keyboard, mouse));
        }
        self.devices.as_mut().ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn mouse(&mut self, events: &[(u16, u16, i32)]) -> io::Result<()> {
        self.devices()?.1.send(events)
    }
}

fn code(button: Button) -> u16 {
    0x110 + button as u16
}

impl Hand for System {
    fn key(&mut self, key: &Key, down: bool) -> io::Result<()> {
        self.devices()?.0.send(&[(KEY, key.linux, down.into())])
    }

    /// There is no way to type a letter but to press its key.
    fn text(&mut self, text: &str) -> io::Result<()> {
        let mut language = "";
        for letter in text.chars() {
            let own = language_of(letter).unwrap_or(if language.is_empty() { "en" } else { language });
            if own != language {
                // Where it cannot be changed, the present one may be right.
                let _ = set_layout(own);
                language = own;
            }
            let Some((key, shift)) = key_for(letter, language == "ru").and_then(|(code, shift)| Some((find(code)?, shift))) else { continue };
            let shift_key = find(LEFT_SHIFT).filter(|_| shift);
            for key in shift_key.iter().copied().chain([key]) {
                self.key(key, true)?;
            }
            for key in [key].into_iter().chain(shift_key) {
                self.key(key, false)?;
            }
        }
        Ok(())
    }

    fn button(&mut self, button: Button, down: bool) -> io::Result<()> {
        self.mouse(&[(KEY, code(button), down.into())])
    }

    fn move_by(&mut self, x: i32, y: i32) -> io::Result<()> {
        self.mouse(&[(REL, 0, x), (REL, 1, y)])
    }

    /// The desktop decides which screen it is.
    fn move_to(&mut self, x: u16, y: u16, _: Option<Area>) -> io::Result<()> {
        self.mouse(&[(ABS, 0, x.min(FAR).into()), (ABS, 1, y.min(FAR).into())])
    }

    fn wheel(&mut self, clicks: i32) -> io::Result<()> {
        self.mouse(&[(REL, WHEEL, clicks)])
    }
}

fn language_of(letter: char) -> Option<&'static str> {
    match letter {
        'a'..='z' | 'A'..='Z' => Some("en"),
        'а'..='я' | 'А'..='Я' | 'ё' | 'Ё' => Some("ru"),
        _ => None,
    }
}

/// The key for a letter, and whether Shift is needed.
fn key_for(letter: char, russian: bool) -> Option<(u8, bool)> {
    // From the key of 1 on, as they are on the keyboard.
    const LATIN: [(&str, &str); 2] = [("1234567890", "!@#$%^&*()"), ("-=[]\\", "_+{}|")];
    const LATIN_LATER: (&str, &str) = (";'`,./", ":\"~<>?");
    const CYRILLIC: &str = "фисвуапршолдьтщзйкыегмцчня";
    const CYRILLIC_LATER: [(char, u8); 7] = [('х', 47), ('ъ', 48), ('ж', 51), ('э', 52), ('ё', 53), ('б', 54), ('ю', 55)];
    let place = |list: &str, letter: char, first: u8| list.chars().position(|c| c == letter).map(|n| first + n as u8);
    if letter == ' ' {
        return Some((44, false));
    }
    if russian {
        let low = letter.to_lowercase().next()?;
        let code = place(CYRILLIC, low, 4).or_else(|| CYRILLIC_LATER.iter().find(|(c, _)| *c == low).map(|(_, code)| *code));
        if let Some(code) = code {
            return Some((code, low != letter));
        }
        // These are elsewhere on a Russian keyboard.
        match letter {
            '.' => return Some((56, false)),
            ',' => return Some((56, true)),
            '"' => return Some((31, true)),
            ';' => return Some((33, true)),
            ':' => return Some((35, true)),
            '?' => return Some((36, true)),
            _ => {}
        }
    }
    if letter.is_ascii_alphabetic() {
        return Some((letter.to_ascii_lowercase() as u8 - b'a' + 4, letter.is_ascii_uppercase()));
    }
    for ((plain, shifted), first) in LATIN.into_iter().zip([30, 45]).chain([(LATIN_LATER, 51)]) {
        if let Some(code) = place(plain, letter, first) {
            return Some((code, false));
        }
        if let Some(code) = place(shifted, letter, first) {
            return Some((code, true));
        }
    }
    None
}

/// KDE tells and changes the language. Others have no way to do it.
struct Layouts(zbus::blocking::Connection);

impl Layouts {
    fn new() -> io::Result<Self> {
        zbus::blocking::Connection::session().map(Self).map_err(|e| io::Error::new(io::ErrorKind::Unsupported, e))
    }

    fn call<T>(&self, method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> io::Result<T>
    where
        T: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let unsupported = |e: zbus::Error| io::Error::new(io::ErrorKind::Unsupported, e);
        let answer = self.0.call_method(Some("org.kde.keyboard"), "/Layouts", Some("org.kde.KeyboardLayouts"), method, body).map_err(unsupported)?;
        answer.body().deserialize().map_err(unsupported)
    }

    /// Their short names, and which one it is now.
    fn list(&self) -> io::Result<(Vec<String>, usize)> {
        let all: Vec<(String, String, String)> = self.call("getLayoutsList", &())?;
        let now: u32 = self.call("getLayout", &())?;
        Ok((all.into_iter().map(|(short, ..)| short).collect(), now as usize))
    }
}

/// The language keys type in.
pub fn layout() -> io::Result<String> {
    let (all, now) = Layouts::new()?.list()?;
    all.into_iter().nth(now).ok_or_else(|| io::ErrorKind::NotFound.into())
}

pub fn set_layout(language: &str) -> io::Result<String> {
    let layouts = Layouts::new()?;
    let (all, now) = layouts.list()?;
    let wanted = |name: &String| name.eq_ignore_ascii_case(language) || (language.eq_ignore_ascii_case("en") && ["us", "gb", "au", "ca"].contains(&name.to_lowercase().as_str()));
    if let Some(present) = all.get(now).filter(|n| wanted(n)) {
        return Ok(present.clone());
    }
    let place = all.iter().position(wanted).ok_or(io::ErrorKind::NotFound)?;
    if !layouts.call::<bool>("setLayout", &(place as u32))? {
        return Err(io::Error::other("the desktop did not change the language"));
    }
    Ok(all[place].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_on_their_keys() {
        for (letter, code, shift) in [('a', 4, false), ('Z', 29, true), ('0', 39, false), (')', 39, true), ('\\', 49, false), ('_', 45, true), (';', 51, false), ('?', 56, true)] {
            assert_eq!(key_for(letter, false), Some((code, shift)), "{letter}");
        }
        for (letter, code, shift) in [('й', 20, false), ('Ф', 4, true), ('я', 29, false), ('Ё', 53, true), ('ю', 55, false), ('.', 56, false), ('5', 34, false)] {
            assert_eq!(key_for(letter, true), Some((code, shift)), "{letter}");
        }
        assert_eq!(key_for('字', false), None);
    }
}
