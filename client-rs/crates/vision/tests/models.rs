//! With the real models, where they are installed.

use std::{env, fs, path::PathBuf, time::Instant};

use usbridge_vision::{Files, Finder, Picture, marked, missing};

#[test]
#[ignore = "needs the models and ONNX Runtime"]
fn a_screenshot_is_understood() {
    let home = env::home_dir().unwrap();
    let files = Files::find().unwrap();
    assert_eq!(missing(&files), 0);
    let start = Instant::now();
    let finder = Finder::load(&files).unwrap();
    println!("loaded in {:?}", start.elapsed());
    let file = env::var_os("SCREENSHOT").map_or_else(|| home.join(".usbridge/localui/test_screenshot.png"), PathBuf::from);
    let picture = Picture::from_png(&fs::read(file).unwrap()).unwrap();
    for text in [false, false, true, true] {
        let start = Instant::now();
        let screen = finder.screen(&picture, text).unwrap();
        println!("{}: {} icons, {} lines in {:?}", screen.backend, screen.icons.len(), screen.text.len(), start.elapsed());
        assert!(!screen.icons.is_empty() && screen.text.is_empty() != text);
        if let (true, Some(to)) = (text, env::var_os("MARKED")) {
            fs::write(to, marked(&picture, &screen).to_png()).unwrap();
            screen.text.iter().for_each(|t| println!("{} {:.2} {}", t.id, t.confidence, t.text));
        }
    }
}
