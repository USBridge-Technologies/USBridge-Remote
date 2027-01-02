//! How fast screens are read here and how well, with the real models:
//!
//! `cargo test --release -p usbridge-vision --test benchmark -- --ignored --nocapture`

use std::{fs, path::Path, time::{Duration, Instant}};

use usbridge_vision::{Area, Files, Finder, Picture, Text, download, missing};

const SCREENS: [&str; 3] = ["files", "code", "settings"];
const TIMES: usize = 5;

struct Word {
    bbox: Area,
    text: String,
}

fn screen(name: &str) -> (Picture, Vec<Word>) {
    let file = |ending: &str| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens").join(format!("{name}.{ending}"));
    let word = |line: &str| {
        let parts: Vec<_> = line.splitn(5, ' ').collect();
        let at = |i: usize| parts[i].parse().unwrap();
        Word { bbox: Area { x1: at(0), y1: at(1), x2: at(2), y2: at(3) }, text: parts[4].into() }
    };
    let words = fs::read_to_string(file("txt")).unwrap().lines().map(word).collect();
    (Picture::from_png(&fs::read(file("png")).unwrap()).unwrap(), words)
}

fn holds(line: &Area, word: &Area) -> bool {
    let (x, y) = word.middle();
    (line.x1..=line.x2).contains(&x) && (line.y1..=line.y2).contains(&y)
}

/// How many of the words were read right, and how many that were read are
/// there. Every word counts once.
fn score(words: &[Word], found: &[Text]) -> (f64, f64) {
    let mut read: Vec<Vec<&str>> = found.iter().map(|t| t.text.split_whitespace().collect()).collect();
    let all: usize = read.iter().map(Vec::len).sum();
    let mut right = 0;
    for word in words {
        for (line, left) in found.iter().zip(&mut read) {
            if holds(&line.bbox, &word.bbox) && let Some(at) = left.iter().position(|t| *t == word.text) {
                left.remove(at);
                right += 1;
                break;
            }
        }
    }
    (right as f64 / words.len() as f64, right as f64 / all.max(1) as f64)
}

/// Of all threads. Zero where the system does not tell it so simply.
fn processor_time() -> Duration {
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let ticks = stat.rsplit(')').next().unwrap_or_default().split_whitespace().skip(11).take(2).filter_map(|t| t.parse::<u64>().ok()).sum::<u64>();
    Duration::from_millis(ticks * 10)
}

/// The median, and the processor time of one.
fn timed<T>(mut work: impl FnMut() -> T) -> (Duration, Duration, T) {
    let (mut took, used) = (Vec::new(), processor_time());
    let mut last = None;
    for _ in 0..TIMES {
        let start = Instant::now();
        last = Some(work());
        took.push(start.elapsed());
    }
    took.sort();
    (took[TIMES / 2], (processor_time() - used) / TIMES as u32, last.unwrap())
}

#[test]
#[ignore = "needs the models and ONNX Runtime"]
fn screens_are_read() {
    let files = Files::find().unwrap();
    if missing(&files) > 0 {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        tokio::runtime::Runtime::new().unwrap().block_on(download(&files, |_| ())).unwrap();
    }
    let start = Instant::now();
    let finder = Finder::load(&files).unwrap();
    println!("loaded in {:.0?}, {}, from {}", start.elapsed(), finder.screen(&Picture::from_rgba(&[0; 4096], 32, 32), false).unwrap().backend, files.library.display());
    println!("{:9} {:>9} {:>9} {:>9} {:>9} {:>9} {:>6} {:>6}", "screen", "icons", "text", "cpu", "a change", "no change", "read", "right");
    for name in SCREENS {
        let (picture, words) = screen(name);
        let (icons, _, _) = timed(|| finder.icons(&picture).unwrap());
        let (all, used, found) = timed(|| finder.text(&picture, |_| ()).unwrap());
        let (read, right) = score(&words, &found);

        // What an assistant waits for: two words far apart go and come back, as
        // where somebody types and a clock goes on.
        let mut other = picture.clone();
        for gone in [&words[words.len() / 2].bbox, &words[2].bbox] {
            for y in gone.y1 as usize..gone.y2 as usize {
                let at = |x: f64| (y * picture.width + x as usize) * 3;
                let beside = picture.pixels[at(gone.x1 - 3.0)..][..3].to_vec();
                other.pixels[at(gone.x1)..at(gone.x2)].chunks_exact_mut(3).for_each(|p| p.copy_from_slice(&beside));
            }
        }
        finder.screen(&picture, true).unwrap();
        let mut turn = 0;
        let (change, _, _) = timed(|| {
            turn += 1;
            finder.screen(if turn % 2 == 1 { &other } else { &picture }, true).unwrap()
        });
        // All that did not change is as it was.
        let after = finder.screen(&picture, true).unwrap();
        assert!(score(&words, &after.text).0 > read - 0.01, "{} of {}", after.text.len(), found.len());
        let (still, _, _) = timed(|| finder.screen(&picture, true).unwrap());
        println!("{name:9} {icons:>9.0?} {all:>9.0?} {used:>9.0?} {change:>9.0?} {still:>9.0?} {:>5.1}% {:>5.1}%", read * 100.0, right * 100.0);
        if std::env::var_os("LINES").is_some() {
            found.iter().for_each(|t| println!("    {:4.0} {:4.0} {:.2} {}", t.bbox.x1, t.bbox.y1, t.confidence, t.text));
        }
    }
}
