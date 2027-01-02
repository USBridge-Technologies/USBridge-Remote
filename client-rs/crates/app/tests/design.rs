//! Keeps the design in one place.

use std::{fs, path::PathBuf};

fn sources() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ui/ui");
    let mut files = Vec::new();
    for folder in ["", "kit", "screens"] {
        for entry in fs::read_dir(root.join(folder)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "slint") {
                files.push((path.file_name().unwrap().to_string_lossy().into_owned(), fs::read_to_string(&path).unwrap()));
            }
        }
    }
    assert!(files.len() > 8);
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
    let kit = |f: &str| ["tokens.slint", "basics.slint", "controls.slint", "layout.slint"].contains(&f);
    let found = offenders(r"\b(Text|TextInput|LineEdit|ComboBox|CheckBox|Switch)\s*\{|\bfont-family\b|\bfont-size:\s*\d+(\.\d+)?px", |f| kit(f) || f == "app.slint");
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn shades_of_danger_and_the_disabled_look_have_names() {
    let found = offenders(r"danger(-hover)?\.with-alpha|enabled \? 1 : [\d.]", |f| f == "tokens.slint");
    assert!(found.is_empty(), "{found:#?}");
}
