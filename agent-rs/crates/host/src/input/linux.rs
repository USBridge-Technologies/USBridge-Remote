//! Linux: a keyboard and a mouse made up with uinput. It works on Wayland and
//! X11 alike, but the user must be allowed to use `/dev/uinput`.

use std::{io, time::{Duration, Instant}};

use super::{Area, Button, FAR, Hand, Key, device::{ABS, Device, KEY, REL, SET_EVENT, SET_KEY, SET_REL, WHEEL}, find, keys::KEYS};

const LEFT_SHIFT: u8 = 225;
const TRY_AGAIN: Duration = Duration::from_secs(3);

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
            let mouse = Device::mouse("usbridge-mouse", 0x5678, &[&buttons[..], &[(SET_REL, WHEEL)]].concat())?;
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

/// KDE tells and changes the language.
struct Kde(zbus::blocking::Connection);

impl Kde {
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

/// X11 has up to four of them for a keyboard.
struct X11 {
    connection: x11rb::rust_connection::RustConnection,
    root: u32,
}

fn unknown(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, error)
}

/// `evdev`, the keyboard, the layouts, their variants and the options, each
/// with a zero behind it.
fn names(rules: &[u8]) -> Vec<String> {
    let layouts = rules.split(|b| *b == 0).nth(2).unwrap_or_default();
    String::from_utf8_lossy(layouts).split(',').map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).collect()
}

impl X11 {
    fn new() -> io::Result<Self> {
        use x11rb::{connection::Connection, protocol::xkb::ConnectionExt};
        let (connection, screen) = x11rb::connect(None).map_err(unknown)?;
        connection.xkb_use_extension(1, 0).map_err(unknown)?.reply().map_err(unknown)?;
        let root = connection.setup().roots[screen].root;
        Ok(Self { connection, root })
    }

    fn list(&self) -> io::Result<(Vec<String>, usize)> {
        use x11rb::protocol::{xkb::{ConnectionExt as _, ID}, xproto::{AtomEnum, ConnectionExt as _}};
        let x = &self.connection;
        let property = x.intern_atom(false, b"_XKB_RULES_NAMES").map_err(unknown)?.reply().map_err(unknown)?.atom;
        let rules = x.get_property(false, self.root, property, AtomEnum::STRING, 0, 1024).map_err(unknown)?.reply().map_err(unknown)?;
        let state = x.xkb_get_state(ID::USE_CORE_KBD.into()).map_err(unknown)?.reply().map_err(unknown)?;
        Ok((names(&rules.value), u8::from(state.group).into()))
    }

    fn switch(&self, place: usize) -> io::Result<()> {
        use x11rb::protocol::{xkb::{ConnectionExt, Group, ID}, xproto::ModMask};
        let group = Group::from(u8::try_from(place).ok().filter(|p| *p < 4).ok_or(io::ErrorKind::NotFound)?);
        let none = ModMask::from(0u8);
        self.connection.xkb_latch_lock_state(ID::USE_CORE_KBD.into(), none, none, true, group, none, false, 0).map_err(unknown)?.check().map_err(unknown)
    }
}

/// `[('xkb', 'us'), ('xkb', 'ru+phonetic')]`, the last one used first.
fn sources(text: &str) -> Vec<String> {
    let mut quoted = text.split('\'').skip(1).step_by(2);
    let mut all = Vec::new();
    while let (Some(kind), Some(name)) = (quoted.next(), quoted.next()) {
        if kind == "xkb" {
            all.push(name.split('+').next().unwrap_or(name).to_owned());
        }
    }
    all
}

/// GNOME tells its settings, but nobody else may switch.
fn of_gnome() -> io::Result<String> {
    let ask = |key: &str| {
        let answer = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.input-sources", key]).output().map_err(unknown)?;
        io::Result::Ok(sources(&String::from_utf8_lossy(&answer.stdout)))
    };
    // Empty until the user has switched for the first time.
    let mut used = ask("mru-sources")?;
    if used.is_empty() {
        used = ask("sources")?;
    }
    used.into_iter().next().ok_or_else(|| io::ErrorKind::Unsupported.into())
}

fn is_gnome() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|names| names.split(':').any(|n| n.eq_ignore_ascii_case("gnome")))
}

/// The present one. The same names mean English to people.
fn is_wanted(name: &str, language: &str) -> bool {
    name.eq_ignore_ascii_case(language) || (language.eq_ignore_ascii_case("en") && ["us", "gb", "au", "ca"].contains(&name.to_lowercase().as_str()))
}

/// The language keys type in.
pub fn layout() -> io::Result<String> {
    if let Ok((all, now)) = Kde::new().and_then(|k| k.list()) {
        return all.into_iter().nth(now).ok_or_else(|| io::ErrorKind::NotFound.into());
    }
    if is_gnome() {
        return of_gnome();
    }
    if !crate::screens::is_x11() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let (all, now) = X11::new()?.list()?;
    all.into_iter().nth(now).ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Switches to it with `switch`, unless it is the present one.
fn choose(all: &[String], now: usize, language: &str, switch: impl FnOnce(usize) -> io::Result<()>) -> io::Result<String> {
    if let Some(present) = all.get(now).filter(|n| is_wanted(n, language)) {
        return Ok(present.clone());
    }
    let place = all.iter().position(|n| is_wanted(n, language)).ok_or(io::ErrorKind::NotFound)?;
    switch(place)?;
    Ok(all[place].clone())
}

pub fn set_layout(language: &str) -> io::Result<String> {
    if let Ok(kde) = Kde::new()
        && let Ok((all, now)) = kde.list()
    {
        return choose(&all, now, language, |place| if kde.call("setLayout", &(place as u32))? { Ok(()) } else { Err(io::Error::other("the desktop did not change the language")) });
    }
    if is_gnome() {
        return of_gnome().and_then(|now| if is_wanted(&now, language) { Ok(now) } else { Err(io::ErrorKind::Unsupported.into()) });
    }
    if !crate::screens::is_x11() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let x11 = X11::new()?;
    let (all, now) = x11.list()?;
    choose(&all, now, language, |place| x11.switch(place))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktops_tell_their_languages() {
        assert_eq!(names(b"evdev\0pc105\0us,ru\0,winkeys\0grp:alt_shift_toggle\0"), ["us", "ru"]);
        assert_eq!(sources("[('xkb', 'ru+phonetic'), ('ibus', 'mozc-jp'), ('xkb', 'us')]\n"), ["ru", "us"]);
        assert!(sources("@a(ss) []").is_empty() && names(b"").is_empty());
    }

    #[test]
    fn a_language_is_switched_only_when_it_is_another() {
        let all = ["us", "ru"].map(str::to_owned);
        let refuse = |_| -> io::Result<()> { panic!("it is there already") };
        assert_eq!(choose(&all, 0, "en", refuse).unwrap(), "us");
        let mut to = None;
        assert_eq!(choose(&all, 0, "RU", |place| { to = Some(place); Ok(()) }).unwrap(), "ru");
        assert_eq!(to, Some(1));
        assert_eq!(choose(&all, 0, "de", |_| Ok(())).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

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

    /// Switches the language of an X server with `us,ru`, made for it.
    #[test]
    #[ignore = "switches the language"]
    fn x11_switches_the_language() {
        let x11 = X11::new().unwrap();
        assert_eq!(x11.list().unwrap(), (vec!["us".to_owned(), "ru".to_owned()], 0));
        x11.switch(1).unwrap();
        assert_eq!(x11.list().unwrap().1, 1);
        x11.switch(0).unwrap();
        assert_eq!(x11.list().unwrap().1, 0);
        assert!(x11.switch(4).is_err());
    }
}
