//! From the numbers of the models to areas and letters.

use crate::{Area, Icon, area::best_of};

pub(crate) const ICON_SIZE: usize = 640;
/// Places the icon model looks at.
pub(crate) const ANCHORS: usize = 8400;
pub(crate) const TEXT_SIZE: usize = 960;
pub(crate) const LINE_WIDTH: usize = 320;
pub(crate) const LINE_HEIGHT: usize = 48;
/// From left to right of a line.
pub(crate) const STEPS: usize = 40;
/// The first is none, then those of `letters.txt`; the last is never one.
pub(crate) const LETTERS: usize = 165;

pub(crate) fn icons(raw: &[f32]) -> Vec<Icon> {
    const SURE: f32 = 0.05;
    const OVERLAP: f64 = 0.1;
    if raw.len() != 5 * ANCHORS {
        return Vec::new();
    }
    let value = |row: usize, i: usize| f64::from(raw[row * ANCHORS + i]);
    let icon = |i: usize| {
        let (x, y, w, h) = (value(0, i), value(1, i), value(2, i) / 2.0, value(3, i) / 2.0);
        Icon { bbox: Area { x1: x - w, y1: y - h, x2: x + w, y2: y + h }, confidence: value(4, i), ..Icon::default() }
    };
    let found = (0..ANCHORS).filter(|i| raw[4 * ANCHORS + i] > SURE).map(icon).collect();
    best_of(found, |i| &i.bbox, |i| i.confidence, OVERLAP)
}

/// Every pixel that has a set one within `across` and `down` of it.
fn spread(set: &[bool], width: usize, across: usize, down: usize) -> Vec<bool> {
    let height = set.len() / width;
    let mut wide = vec![false; set.len()];
    for y in 0..height {
        let row = &set[y * width..(y + 1) * width];
        for x in (0..width).filter(|x| row[*x]) {
            wide[y * width + x.saturating_sub(across)..=y * width + (x + across).min(width - 1)].fill(true);
        }
    }
    let mut out = wide.clone();
    for y in 0..height {
        for near in y.saturating_sub(down)..=(y + down).min(height - 1) {
            for x in 0..width {
                out[y * width + x] |= wide[near * width + x];
            }
        }
    }
    out
}

/// Where the lines of text are, by how likely each pixel is part of one.
pub(crate) fn lines(likely: &[f32]) -> Vec<Area> {
    const PIXEL: f32 = 0.2;
    // Texture and noise light up too, but faintly.
    const LINE: f64 = 0.45;
    // Letters are found a little smaller than they are.
    const GROW: f64 = 1.5;
    if likely.len() != TEXT_SIZE * TEXT_SIZE {
        return Vec::new();
    }
    let set: Vec<bool> = likely.iter().map(|v| *v > PIXEL).collect();
    // Bridges the gaps between words.
    let mut left = spread(&set, TEXT_SIZE, 10, 1);
    let mut found = Vec::new();
    let mut queue = Vec::new();
    for start in 0..left.len() {
        if !std::mem::take(&mut left[start]) {
            continue;
        }
        let (mut x1, mut y1, mut x2, mut y2) = (TEXT_SIZE, TEXT_SIZE, 0, 0);
        let (mut sum, mut count) = (0.0, 0u32);
        queue.push(start);
        while let Some(at) = queue.pop() {
            let (x, y) = (at % TEXT_SIZE, at / TEXT_SIZE);
            (x1, y1, x2, y2) = (x1.min(x), y1.min(y), x2.max(x + 1), y2.max(y + 1));
            if set[at] {
                sum += f64::from(likely[at]);
                count += 1;
            }
            for ny in y.saturating_sub(1)..=(y + 1).min(TEXT_SIZE - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(TEXT_SIZE - 1) {
                    if std::mem::take(&mut left[ny * TEXT_SIZE + nx]) {
                        queue.push(ny * TEXT_SIZE + nx);
                    }
                }
            }
        }
        let (width, height) = ((x2 - x1) as f64, (y2 - y1) as f64);
        if width < 2.0 || height < 2.0 || sum / f64::from(count.max(1)) < LINE {
            continue;
        }
        let area = Area { x1: x1 as f64, y1: y1 as f64, x2: x2 as f64, y2: y2 as f64 }.grown(width * height * GROW / (2.0 * (width + height)));
        let whole = TEXT_SIZE as f64;
        found.push(Area { x1: area.x1.max(0.0), y1: area.y1.max(0.0), x2: area.x2.min(whole), y2: area.y2.min(whole) });
    }
    found
}

/// The text of a line and how sure it is.
pub(crate) fn text(raw: &[f32], letters: &[&str]) -> (String, f64) {
    let (mut text, mut sum, mut count, mut before) = (String::new(), 0.0, 0u32, 0);
    for step in raw.chunks_exact(LETTERS) {
        let (best, sure) = step.iter().enumerate().fold((0, f32::MIN), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
        // The same letter over two steps is one; a real double has none between.
        if best != before && let Some(letter) = best.checked_sub(1).and_then(|i| letters.get(i)) {
            text.push_str(letter);
            sum += f64::from(sure);
            count += 1;
        }
        before = best;
    }
    (text, sum / f64::from(count.max(1)))
}

/// A long line in parts the model can read.
pub(crate) fn parts(line: &Area) -> Vec<Area> {
    // Wider ones get squeezed.
    const WIDEST: f64 = 6.0;
    let (width, height) = (line.width(), line.height());
    if height <= 0.0 || width / height <= WIDEST {
        return vec![*line];
    }
    let part = WIDEST * height;
    let step = part * 0.85;
    (0..=(width / step) as usize)
        .map(|i| line.x1 + i as f64 * step)
        .map(|x1| Area { x1, x2: (x1 + part).min(line.x2), ..*line })
        .filter(|part| part.width() >= height)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_come_from_their_middles() {
        let mut raw = vec![0.0; 5 * ANCHORS];
        for (i, sure) in [(7, 0.8), (8, 0.6), (9, 0.04)] {
            for (row, value) in [100.0, 50.0, 20.0, 10.0, sure].into_iter().enumerate() {
                raw[row * ANCHORS + i] = value;
            }
        }
        let found = icons(&raw);
        assert_eq!(found.len(), 1, "one over the other, and one unsure");
        assert_eq!(found[0].bbox, Area { x1: 90.0, y1: 45.0, x2: 110.0, y2: 55.0 });
        assert!(icons(&[0.0; 3]).is_empty());
    }

    #[test]
    fn words_of_a_line_are_one_and_noise_is_none() {
        let mut likely = vec![0.0; TEXT_SIZE * TEXT_SIZE];
        let mut fill = |x: std::ops::Range<usize>, y: std::ops::Range<usize>, value: f32| {
            y.for_each(|y| likely[y * TEXT_SIZE + x.start..y * TEXT_SIZE + x.end].fill(value));
        };
        fill(100..140, 100..110, 0.9);
        fill(150..200, 100..110, 0.9);
        fill(500..540, 500..510, 0.3);
        let found = lines(&likely);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].x1 < 100.0 && found[0].x2 > 200.0 && found[0].height() < 40.0, "{found:?}");
    }

    #[test]
    fn letters_repeat_only_after_a_gap() {
        let raw: Vec<f32> = [1, 1, 0, 1, 2, 164].iter().flat_map(|best| (0..LETTERS).map(move |i| if i == *best { 0.5 } else { 0.0 })).collect();
        assert_eq!(text(&raw, &["a", "b"]), ("aab".into(), 0.5));
        assert_eq!(text(&[], &["a"]), (String::new(), 0.0));
    }

    #[test]
    fn long_lines_are_read_in_parts() {
        let line = Area { x1: 0.0, y1: 0.0, x2: 200.0, y2: 10.0 };
        let all = parts(&line);
        assert!(all.len() > 3 && all.iter().all(|p| p.width() <= 60.0 && p.width() >= 10.0), "{all:?}");
        assert_eq!(all.last().unwrap().x2, 200.0);
        assert_eq!(parts(&Area { x2: 50.0, ..line }).len(), 1);
    }
}
