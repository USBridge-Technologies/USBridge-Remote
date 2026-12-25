//! The names inputs have in a layout.

/// What a control presses: a Windows virtual-key code, a button of the mouse
/// or a click of its wheel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Key(u8),
    /// 1 is left, 2 the middle one, 3 right.
    Button(u8),
    /// Up is positive.
    Wheel(i32),
}

const NAMED: [(&str, Input); 60] = [
    ("LMB", Input::Button(1)), ("MMB", Input::Button(2)), ("RMB", Input::Button(3)), ("WHEELUP", Input::Wheel(1)), ("WHEELDOWN", Input::Wheel(-1)),
    ("SHIFT", Input::Key(0xA0)), ("CTRL", Input::Key(0xA2)), ("ALT", Input::Key(0xA4)), ("WIN", Input::Key(0x5B)),
    ("RSHIFT", Input::Key(0xA1)), ("RCTRL", Input::Key(0xA3)), ("RALT", Input::Key(0xA5)),
    ("SPACE", Input::Key(0x20)), ("ENTER", Input::Key(0x0D)), ("ESC", Input::Key(0x1B)), ("TAB", Input::Key(0x09)), ("BACKSPACE", Input::Key(0x08)), ("CAPS", Input::Key(0x14)),
    ("UP", Input::Key(0x26)), ("DOWN", Input::Key(0x28)), ("LEFT", Input::Key(0x25)), ("RIGHT", Input::Key(0x27)),
    ("HOME", Input::Key(0x24)), ("END", Input::Key(0x23)), ("PGUP", Input::Key(0x21)), ("PGDN", Input::Key(0x22)), ("INS", Input::Key(0x2D)), ("DEL", Input::Key(0x2E)),
    ("`", Input::Key(0xC0)), ("-", Input::Key(0xBD)), ("=", Input::Key(0xBB)), ("[", Input::Key(0xDB)), ("]", Input::Key(0xDD)), ("\\", Input::Key(0xDC)),
    (";", Input::Key(0xBA)), ("'", Input::Key(0xDE)), (",", Input::Key(0xBC)), (".", Input::Key(0xBE)), ("/", Input::Key(0xBF)),
    ("NUM0", Input::Key(0x60)), ("NUM1", Input::Key(0x61)), ("NUM2", Input::Key(0x62)), ("NUM3", Input::Key(0x63)), ("NUM4", Input::Key(0x64)),
    ("NUM5", Input::Key(0x65)), ("NUM6", Input::Key(0x66)), ("NUM7", Input::Key(0x67)), ("NUM8", Input::Key(0x68)), ("NUM9", Input::Key(0x69)),
    ("NUM*", Input::Key(0x6A)), ("NUM+", Input::Key(0x6B)), ("NUM-", Input::Key(0x6D)), ("NUM.", Input::Key(0x6E)), ("NUM/", Input::Key(0x6F)),
    ("PRTSC", Input::Key(0x2C)), ("PAUSE", Input::Key(0x13)),
    // As other programs write them.
    ("ESCAPE", Input::Key(0x1B)), ("RETURN", Input::Key(0x0D)), ("DELETE", Input::Key(0x2E)), ("INSERT", Input::Key(0x2D)),
];
/// The entries of `NAMED` that repeat another one.
const ALIASES: usize = 4;

pub fn parse(name: &str) -> Option<Input> {
    let name = name.trim().to_ascii_uppercase();
    if let Some((_, input)) = NAMED.iter().find(|(n, _)| *n == name) {
        return Some(*input);
    }
    match name.as_bytes() {
        [key @ (b'A'..=b'Z' | b'0'..=b'9')] => Some(Input::Key(*key)),
        [b'F', number @ ..] if number.iter().all(u8::is_ascii_digit) => {
            let number: u8 = name[1..].parse().ok()?;
            (1..=24).contains(&number).then(|| Input::Key(0x70 + number - 1))
        }
        _ => None,
    }
}

/// Every name there is to choose from: the mouse, modifiers, letters, then
/// the rest.
pub fn names() -> Vec<String> {
    let named = |range: std::ops::Range<usize>| NAMED[range].iter().map(|(name, _)| (*name).to_owned());
    let single = ('A'..='Z').chain('0'..='9').map(String::from);
    named(0..12).chain(single).chain(named(12..28)).chain((1..=12).map(|n| format!("F{n}"))).chain(named(28..NAMED.len() - ALIASES)).collect()
}

pub fn is_modifier(name: &str) -> bool {
    matches!(parse(name), Some(Input::Key(0xA0..=0xA5 | 0x5B)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_offered_means_something_else() {
        let names = names();
        let inputs: Vec<_> = names.iter().map(|n| parse(n).unwrap_or_else(|| panic!("{n}"))).collect();
        for (i, input) in inputs.iter().enumerate() {
            assert!(!inputs[..i].contains(input), "{} is there twice", names[i]);
        }
    }

    #[test]
    fn names_are_read_leniently_and_nonsense_is_not() {
        assert_eq!(parse(" w "), Some(Input::Key(b'W')));
        assert_eq!(parse("f12"), Some(Input::Key(0x7B)));
        assert_eq!(parse("F"), Some(Input::Key(b'F')));
        for nonsense in ["", "F0", "F25", "F999", "WW", "é"] {
            assert_eq!(parse(nonsense), None, "{nonsense}");
        }
        assert!(is_modifier("ctrl") && !is_modifier("G") && !is_modifier("LMB"));
    }
}
