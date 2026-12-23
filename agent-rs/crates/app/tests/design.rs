//! The agent has no colours, texts or inputs of its own: all come from the
//! kit it shares with the client.

#[test]
fn screens_use_the_kit() {
    let raw = regex::Regex::new(r"#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bColors\.|:\s*(white|black|red|green|blue)\s*;|\b(Text|TextInput|LineEdit|ComboBox|CheckBox|Switch)\s*\{|\bfont-family:\s*\x22|\bfont-size:\s*\d+(\.\d+)?px").unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let files: Vec<_> = [root.clone(), root.join("screens")].iter().flat_map(|f| std::fs::read_dir(f).unwrap()).map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "slint")).collect();
    assert!(files.len() >= 9);
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let found: Vec<_> = raw.find_iter(&text).map(|m| m.as_str()).collect();
        assert!(found.is_empty(), "{}: {found:?}", file.display());
    }
}
