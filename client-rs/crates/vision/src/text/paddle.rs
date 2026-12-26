//! Reads with the models of PaddleOCR: DBNet finds the lines, SVTR reads them.

use std::sync::Mutex;

use super::Reader;
use crate::{Area, Error, Files, Picture, Text, area::best_of, lock, model::Model};

const TEXT_SIZE: usize = 960;
const LINE_WIDTH: usize = 320;
const LINE_HEIGHT: usize = 48;
/// From left to right of a line.
const STEPS: usize = 40;
/// The first is none, then those of `letters.txt`; the last is never one.
const LETTERS: usize = 165;

pub(crate) struct Paddle {
    lines: Mutex<Model>,
    reader: Mutex<Model>,
    letters: Vec<&'static str>,
}

impl Reader for Paddle {
    fn is_quick(&self) -> bool {
        false
    }

    fn read(&self, picture: &Picture, wanted: &dyn Fn(&Area) -> bool, placed: &mut dyn FnMut(Vec<Text>)) -> Result<Vec<Text>, Error> {
        let mut lines = self.lines(picture)?;
        lines.retain(|line| wanted(line));
        // Reading takes far longer than finding.
        placed(lines.iter().map(|bbox| Text { bbox: *bbox, ..Text::default() }).collect());
        self.words(picture, &lines)
    }
}

impl Paddle {
    pub(crate) fn load(files: &Files) -> Result<Self, Error> {
        let size = |side: usize| side as i64;
        let lines = Model::load(files, "dbnet.onnx", vec![3, size(TEXT_SIZE), size(TEXT_SIZE)], TEXT_SIZE * TEXT_SIZE, true)?;
        let reader = Model::load(files, "svtr.onnx", vec![3, size(LINE_HEIGHT), size(LINE_WIDTH)], STEPS * LETTERS, true)?;
        Ok(Self { lines: lines.into(), reader: reader.into(), letters: include_str!("../letters.txt").lines().collect() })
    }

    fn lines(&self, picture: &Picture) -> Result<Vec<Area>, Error> {
        const SHARED: usize = 150;
        let mut found = Vec::new();
        for tile in tiles(picture.width, picture.height, TEXT_SIZE, SHARED) {
            let (square, place) = picture.crop(&tile).boxed(TEXT_SIZE);
            let mut input = Vec::new();
            square.clearer(false).planes(&mut input);
            let likely = lock(&self.lines).run(input, 1)?;
            found.extend(lines(&likely).iter().map(|line| {
                let a = place.original(line);
                Area { x1: a.x1 + tile.x1, y1: a.y1 + tile.y1, x2: a.x2 + tile.x1, y2: a.y2 + tile.y1 }
            }));
        }
        Ok(largest_of(found))
    }

    fn words(&self, picture: &Picture, lines: &[Area]) -> Result<Vec<Text>, Error> {
        /// More at a time gain little.
        const TOGETHER: usize = 32;
        let parts: Vec<_> = lines
            .iter()
            .enumerate()
            .flat_map(|(line, area)| parts(area).into_iter().map(move |part| (line, picture.crop(&part))))
            .filter(|(_, part)| part.width >= 2 && part.height >= 2)
            .collect();
        let mut read: Vec<Vec<(String, f64)>> = vec![Vec::new(); lines.len()];
        for together in parts.chunks(TOGETHER) {
            let mut input = Vec::with_capacity(together.len() * 3 * LINE_HEIGHT * LINE_WIDTH);
            together.iter().for_each(|(_, part)| line_input(part).planes(&mut input));
            let output = lock(&self.reader).run(input, together.len())?;
            for ((line, _), raw) in together.iter().zip(output.chunks_exact(STEPS * LETTERS)) {
                let (text, sure) = text(raw, &self.letters);
                if !text.is_empty() {
                    read[*line].push((text, sure));
                }
            }
        }
        let whole = |(area, parts): (&Area, Vec<(String, f64)>)| {
            let confidence = parts.iter().map(|p| p.1).sum::<f64>() / parts.len() as f64;
            let text = parts.into_iter().map(|p| p.0).collect::<Vec<_>>().join(" ");
            Text { id: String::new(), bbox: *area, text, confidence }
        };
        Ok(lines.iter().zip(read).filter(|(_, parts)| !parts.is_empty()).map(whole).collect())
    }
}

/// As high as the model takes, and its last column repeated to the right.
fn line_input(part: &Picture) -> Picture {
    let width = (LINE_HEIGHT * part.width).div_ceil(part.height).clamp(1, LINE_WIDTH);
    let small = part.resize(width, LINE_HEIGHT);
    let mut out = Picture::new(LINE_WIDTH, LINE_HEIGHT, 0);
    for (to, from) in out.pixels.chunks_exact_mut(LINE_WIDTH * 3).zip(small.pixels.chunks_exact(width * 3)) {
        let (start, rest) = to.split_at_mut(from.len());
        start.copy_from_slice(from);
        rest.chunks_exact_mut(3).for_each(|p| p.copy_from_slice(&from[from.len() - 3..]));
    }
    out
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
fn lines(likely: &[f32]) -> Vec<Area> {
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
fn text(raw: &[f32], letters: &[&str]) -> (String, f64) {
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
fn parts(line: &Area) -> Vec<Area> {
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

/// One where the parts of a picture lie over each other.
fn largest_of(found: Vec<Area>) -> Vec<Area> {
    best_of(found, |a| a, Area::size, 0.3)
}

/// Squares of `size` that cover a picture, or all of a smaller one.
fn tiles(width: usize, height: usize, size: usize, shared: usize) -> Vec<Area> {
    if width < size || height < size {
        return vec![Area { x1: 0.0, y1: 0.0, x2: width as f64, y2: height as f64 }];
    }
    let starts = |length: usize| {
        let mut starts: Vec<_> = (0..length - size).step_by(size - shared).take_while(|s| s + size < length).collect();
        starts.push(length - size);
        starts
    };
    let across = starts(width);
    let tile = |x: usize, y: usize| Area { x1: x as f64, y1: y as f64, x2: (x + size) as f64, y2: (y + size) as f64 };
    starts(height).into_iter().flat_map(|y| across.iter().map(move |x| tile(*x, y))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x1: f64, y1: f64, x2: f64, y2: f64) -> Area {
        Area { x1, y1, x2, y2 }
    }

    #[test]
    fn tiles_cover_everything_and_share_their_edges() {
        let two = tiles(1920, 1080, 960, 150);
        assert_eq!(two.len(), 6);
        assert_eq!(two[0], area(0.0, 0.0, 960.0, 960.0));
        assert_eq!(two[5], area(960.0, 120.0, 1920.0, 1080.0));
        assert_eq!(tiles(960, 960, 960, 150).len(), 1);
        assert_eq!(tiles(800, 600, 960, 150), [area(0.0, 0.0, 800.0, 600.0)]);
    }

    #[test]
    fn of_two_tiles_the_whole_line_stays() {
        assert_eq!(largest_of(vec![area(0.0, 0.0, 9.0, 10.0), area(0.0, 0.0, 10.0, 10.0)]), [area(0.0, 0.0, 10.0, 10.0)]);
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
