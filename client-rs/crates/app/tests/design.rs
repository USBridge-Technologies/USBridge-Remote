//! Keeps the design in one place.

use std::{fs, path::Path};

fn read(root: &Path, folder: &Path, files: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read(root, &path, files);
        } else if path.extension().is_some_and(|e| e == "slint") {
            let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            files.push((name, fs::read_to_string(&path).unwrap()));
        }
    }
}

/// Every file of the window, by its place in the folder.
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/ui");
    let mut files = Vec::new();
    read(&root, &root, &mut files);
    assert!(files.len() > 40);
    files
}

fn offenders(pattern: &str, allowed: impl Fn(&str) -> bool) -> Vec<String> {
    let pattern = regex::Regex::new(pattern).unwrap();
    let files = sources().into_iter().filter(|(name, _)| !allowed(name));
    files.flat_map(|(name, text)| pattern.find_iter(&text).map(|m| format!("{name}: {}", m.as_str())).collect::<Vec<_>>()).collect()
}

#[test]
fn colours_come_from_the_tokens() {
    let found = offenders(r"#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bColors\.|:\s*(white|black|red|green|blue)\s*;", |f| f == "tokens.slint");
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn screens_use_the_kit_not_raw_text_or_inputs() {
    let kit = |f: &str| f == "tokens.slint" || f.starts_with("kit/");
    let found = offenders(r"\b(Text|TextInput|LineEdit|ComboBox|CheckBox|Switch)\s*\{|\bfont-family\b|\bfont-size:\s*\d+(\.\d+)?px", |f| kit(f) || f == "app.slint");
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn heights_of_controls_suit_a_finger() {
    // Size.control is a mouse's; Viewport.control is the one for both.
    let found = offenders(r"\bSize\.control\s*[;+:*)]|\b(Button|Select|HoldButton|TextField) \{[^{}]*\bheight:", |f| f == "tokens.slint" || f.starts_with("kit/"));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn shades_of_danger_and_the_disabled_look_have_names() {
    let found = offenders(r"danger(-hover)?\.with-alpha|enabled \? 1 : [\d.]", |f| f == "tokens.slint");
    assert!(found.is_empty(), "{found:#?}");
}
