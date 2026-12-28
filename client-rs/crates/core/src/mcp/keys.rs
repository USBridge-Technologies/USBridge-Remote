//! Keys by their names, as USB numbers them.

/// Keys to hold, added up, and the one to press; 0 for none.
pub type Stroke = (u8, u8);

fn modifier(name: &str) -> Option<u8> {
    Some(match name {
        "ctrl" | "control" => 1,
        "shift" => 2,
        "alt" | "option" => 4,
        "super" | "win" | "windows" | "meta" | "cmd" | "command" | "gui" => 8,
        _ => return None,
    })
}

fn code(name: &str) -> Option<u8> {
    if let &[one] = name.as_bytes() {
        let at = |signs: &str| signs.bytes().position(|s| s == one).map(|i| i as u8);
        return at("abcdefghijklmnopqrstuvwxyz").map(|i| 4 + i).or_else(|| at("1234567890").map(|i| 30 + i)).or_else(|| at("-=[]\\").map(|i| 45 + i)).or_else(|| at(";'`,./").map(|i| 51 + i));
    }
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()) {
        return (1..=12).contains(&number).then(|| 57 + number);
    }
    Some(match name {
        "enter" | "return" => 40,
        "esc" | "escape" => 41,
        "backspace" => 42,
        "tab" => 43,
        "space" => 44,
        "minus" => 45,
        "plus" | "equal" => 46,
        "capslock" => 57,
        "printscreen" => 70,
        "insert" => 73,
        "home" => 74,
        "pageup" => 75,
        "delete" | "del" => 76,
        "end" => 77,
        "pagedown" => 78,
        "right" => 79,
        "left" => 80,
        "down" => 81,
        "up" => 82,
        "menu" => 101,
        _ => return None,
    })
}

/// `ctrl+shift+t`, or some of them with spaces between.
pub fn strokes(keys: &str) -> Result<Vec<Stroke>, String> {
    let stroke = |keys: &str| {
        let (mut held, mut pressed) = (0, 0);
        for name in keys.to_lowercase().split('+') {
            match (modifier(name), code(name)) {
                (Some(key), _) => held |= key,
                (None, Some(key)) if pressed == 0 => pressed = key,
                (None, Some(_)) => return Err(format!("only one key at a time, not {keys:?}; put a space between presses")),
                (None, None) => return Err(format!("there is no key {name:?}; try enter, esc, tab, up, pagedown, f5, a, ctrl+l, super")),
            }
        }
        Ok((held, pressed))
    };
    let all = keys.split_whitespace().map(stroke).collect::<Result<Vec<_>, _>>()?;
    if all.is_empty() { Err("no key given".into()) } else { Ok(all) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_names() {
        assert_eq!(strokes("ctrl+L Enter").unwrap(), [(1, 15), (0, 40)]);
        assert_eq!(strokes("Super ctrl+shift+f5 / 0 -").unwrap(), [(8, 0), (3, 62), (0, 56), (0, 39), (0, 45)]);
        assert!(strokes("ctrl+a+b").unwrap_err().contains("one key") && strokes("entr").unwrap_err().contains("\"entr\"") && strokes(" ").is_err());
    }
}
