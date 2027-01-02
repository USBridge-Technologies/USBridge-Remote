//! Reads with the models of PaddleOCR: one finds the lines, one reads them.

use std::sync::Mutex;

use super::Reader;
use crate::{Area, Error, Files, Picture, Text, lock, model::Model, picture::by_rows};

/// The model that finds lines takes sides of these steps.
const STEP: usize = 32;
/// Larger pictures are looked at in parts, which graphics cards have room for.
const LARGEST: usize = 1920;
const LINE_HEIGHT: usize = 48;
/// The widths lines are filled up to, in steps: a graphics card prepares for
/// each width it has not seen.
const LINE_STEP: usize = 160;
const WIDEST: usize = 1920;
/// The processor prepares nothing, and reads lines faster one by one.
const FINE_STEP: usize = 32;
/// How wide all lines are that a graphics card reads at once.
const TOGETHER: usize = 32 * 320;
/// Pixels of a line to each letter the model may tell.
const LETTER: usize = 8;

pub(crate) struct Paddle {
    lines: Mutex<Model>,
    reader: Mutex<Model>,
    /// What the numbers stand for. The first is none, the last a space.
    letters: Vec<&'static str>,
}

impl Reader for Paddle {
    /// Where only the processor works as well, since only what changed is
    /// read again.
    fn is_quick(&self) -> bool {
        true
    }

    fn read(&self, picture: &Picture, wanted: &dyn Fn(&Area) -> bool, _placed: &mut dyn FnMut(Vec<Text>)) -> Result<Vec<Text>, Error> {
        if picture.is_empty() {
            return Ok(Vec::new());
        }
        let mut lines = self.lines(picture)?;
        lines.retain(|line| wanted(line));
        self.words(picture, &lines)
    }
}

impl Paddle {
    pub(crate) fn load(files: &Files) -> Result<Self, Error> {
        let (mut lines, mut reader) = (Model::load(files, "text_lines_v5.onnx", true)?, Model::load(files, "text_words_v5.onnx", true)?);
        let letters: Vec<_> = [""].into_iter().chain(include_str!("../letters.txt").lines()).chain([" "]).collect();
        // As for a screen of the usual size.
        let (width, height) = (1920, 1088);
        lines.prepare(1, width, height, width * height)?;
        for width in [LINE_STEP, 2 * LINE_STEP] {
            reader.prepare(TOGETHER / width, width, LINE_HEIGHT, width / LETTER * letters.len())?;
        }
        Ok(Self { lines: lines.into(), reader: reader.into(), letters })
    }

    fn lines(&self, picture: &Picture) -> Result<Vec<Area>, Error> {
        const SHARED: usize = 160;
        let mut found = Vec::new();
        for tile in tiles(picture.width, picture.height, LARGEST, SHARED) {
            let part = picture.crop(&tile);
            let (width, height) = (part.width.next_multiple_of(STEP), part.height.next_multiple_of(STEP));
            let input = numbers(&part, width, height, [0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
            let likely = lock(&self.lines).run(input, width, height, width * height)?;
            found.extend(lines(&likely, width).iter().map(|line| line.moved(tile.x1, tile.y1)));
        }
        let whole = |a: Area| Area { x1: a.x1.max(0.0), y1: a.y1.max(0.0), x2: a.x2.min(picture.width as f64), y2: a.y2.min(picture.height as f64) };
        Ok(joined(found.into_iter().map(whole).collect()))
    }

    fn words(&self, picture: &Picture, lines: &[Area]) -> Result<Vec<Text>, Error> {
        /// Less sure ones are pictures taken for letters.
        const SURE: f64 = 0.5;
        let (step, together) = if lock(&self.reader).is_accelerated() { (LINE_STEP, TOGETHER) } else { (FINE_STEP, 1) };
        // Those of one width together.
        let mut parts: Vec<_> = lines.iter().enumerate().map(|(at, line)| (at, picture.crop(line))).filter(|(_, p)| p.width >= 2 && p.height >= 2).map(|(at, part)| (at, line_width(&part, step), part)).collect();
        parts.sort_by_key(|(_, width, _)| *width);
        if together > 1 {
            let mut widths: Vec<_> = parts.iter().map(|p| p.1).collect();
            in_fewer_widths(&mut widths);
            parts.iter_mut().zip(widths).for_each(|(part, width)| part.1 = width);
        }
        let mut found: Vec<Option<Text>> = vec![None; lines.len()];
        for same in parts.chunk_by(|a, b| a.1 == b.1) {
            let width = same[0].1;
            let steps = width / LETTER;
            for together in same.chunks((together / width).max(1)) {
                let mut input = Vec::with_capacity(together.len() * 3 * LINE_HEIGHT * width);
                for (_, _, part) in together {
                    let fit = (LINE_HEIGHT * part.width).div_ceil(part.height).clamp(1, width);
                    input.extend(numbers(&part.resize(fit, LINE_HEIGHT), width, LINE_HEIGHT, [0.5; 3], [0.5; 3]));
                }
                let output = lock(&self.reader).run(input, width, LINE_HEIGHT, steps * self.letters.len())?;
                for ((at, _, _), raw) in together.iter().zip(output.chunks_exact(steps * self.letters.len())) {
                    let (text, confidence) = text(raw, &self.letters);
                    let text = in_one_alphabet(&text);
                    if !text.is_empty() && confidence >= SURE {
                        found[*at] = Some(Text { id: String::new(), bbox: lines[*at], text, confidence });
                    }
                }
            }
        }
        Ok(found.into_iter().flatten().collect())
    }
}

/// Of a line, as wide as the model gets it.
fn line_width(part: &Picture, step: usize) -> usize {
    (LINE_HEIGHT * part.width).div_ceil(part.height).next_multiple_of(step).min(WIDEST)
}

/// Letters that look the same in both alphabets, as the rest of the word has
/// them, or else the line: the model takes one for the other.
fn in_one_alphabet(line: &str) -> String {
    const LATIN: &str = "ABCEHKMOPTXaceopxy";
    const RUSSIAN: &str = "АВСЕНКМОРТХасеорху";
    let other = |c: char, from: &str, to: &str| from.chars().position(|f| f == c).and_then(|at| to.chars().nth(at));
    // Whether there are letters only Latin has, and only Russian.
    let only = |text: &str| {
        let latin = text.chars().any(|c| c.is_ascii_alphabetic() && !LATIN.contains(c));
        (latin, text.chars().any(|c| ('\u{400}'..'\u{530}').contains(&c) && !RUSSIAN.contains(c)))
    };
    let as_latin = |word: &str| word.chars().map(|c| other(c, RUSSIAN, LATIN).unwrap_or(c)).collect::<String>();
    let of_line = only(line);
    let word = |word: &str| match only(word) {
        (true, false) => as_latin(word),
        (false, true) => word.chars().map(|c| other(c, LATIN, RUSSIAN).unwrap_or(c)).collect(),
        (false, false) if !of_line.1 => as_latin(word),
        _ => word.to_owned(),
    };
    line.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

/// Lines filled up to the next width, where that costs less than a run of their
/// own. From the narrowest to the widest.
fn in_fewer_widths(widths: &mut [usize]) {
    /// What a graphics card reads in the time it takes to begin.
    const RUN: usize = 1300;
    let mut start = 0;
    for at in 1..widths.len() {
        if widths[at] == widths[at - 1] {
            continue;
        }
        if (at - start) * (widths[at] - widths[start]) < RUN {
            let width = widths[at];
            widths[start..at].fill(width);
        } else {
            start = at;
        }
    }
}

/// What these models take: all blue, then all green, then all red, and nothing
/// to the right of the picture and below.
fn numbers(picture: &Picture, width: usize, height: usize, mean: [f32; 3], spread: [f32; 3]) -> Vec<f32> {
    let mut out = vec![0.0; 3 * width * height];
    for (c, plane) in out.chunks_exact_mut(width * height).enumerate() {
        let value: [f32; 256] = std::array::from_fn(|v| (v as f32 / 255.0 - mean[c]) / spread[c]);
        let fill = |y: usize, line: &mut [f32]| {
            if let Some(from) = picture.pixels.chunks_exact(picture.width * 3).nth(y) {
                line.iter_mut().zip(from.iter().skip(2 - c).step_by(3)).for_each(|(to, v)| *to = value[usize::from(*v)]);
            }
        };
        // Threads for a single line cost more than they bring.
        if height > LINE_HEIGHT { by_rows(plane, width, fill) } else { plane.chunks_exact_mut(width).enumerate().for_each(|(y, line)| fill(y, line)) }
    }
    out
}

/// Where the lines of text are, by how likely each pixel is part of one.
fn lines(likely: &[f32], width: usize) -> Vec<Area> {
    const PIXEL: f32 = 0.3;
    // Texture and noise light up too, but faintly.
    const LINE: f64 = 0.6;
    // Letters are found a little smaller than they are.
    const GROW: f64 = 1.5;
    let height = likely.len() / width;
    let mut left: Vec<bool> = likely.iter().map(|v| *v > PIXEL).collect();
    let mut found = Vec::new();
    let mut queue = Vec::new();
    for start in 0..left.len() {
        if !std::mem::take(&mut left[start]) {
            continue;
        }
        let (mut x1, mut y1, mut x2, mut y2) = (width, height, 0, 0);
        let (mut sum, mut count) = (0.0, 0u32);
        queue.push(start);
        while let Some(at) = queue.pop() {
            let (x, y) = (at % width, at / width);
            (x1, y1, x2, y2) = (x1.min(x), y1.min(y), x2.max(x + 1), y2.max(y + 1));
            sum += f64::from(likely[at]);
            count += 1;
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    if std::mem::take(&mut left[ny * width + nx]) {
                        queue.push(ny * width + nx);
                    }
                }
            }
        }
        let (across, down) = ((x2 - x1) as f64, (y2 - y1) as f64);
        if across < 2.0 || down < 2.0 || sum / f64::from(count.max(1)) < LINE {
            continue;
        }
        let area = Area { x1: x1 as f64, y1: y1 as f64, x2: x2 as f64, y2: y2 as f64 }.grown(across * down * GROW / (2.0 * (across + down)));
        found.push(area);
    }
    found
}

/// The text of a line and how sure it is.
fn text(raw: &[f32], letters: &[&str]) -> (String, f64) {
    let (mut text, mut sum, mut count, mut before) = (String::new(), 0.0, 0u32, 0);
    for step in raw.chunks_exact(letters.len()) {
        let (best, sure) = step.iter().enumerate().fold((0, f32::MIN), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
        // The same letter over two steps is one; a real double has none between.
        if best != before && best != 0 {
            text.push_str(letters[best]);
            sum += f64::from(sure);
            count += 1;
        }
        before = best;
    }
    (text.trim().into(), sum / f64::from(count.max(1)))
}

/// One line where two parts of a picture each have a piece of it, or all.
fn joined(found: Vec<Area>) -> Vec<Area> {
    let mut lines: Vec<Area> = Vec::new();
    for mut line in found {
        // Lines right above each other share a little too.
        let same = |other: &Area, line: &Area| {
            let shared = line.y2.min(other.y2) - line.y1.max(other.y1);
            line.touches(other) && shared > 0.6 * line.height().min(other.height()) && line.height().max(other.height()) < 2.0 * line.height().min(other.height())
        };
        while let Some(at) = lines.iter().position(|other| same(other, &line)) {
            line = line.around(&lines.swap_remove(at));
        }
        lines.push(line);
    }
    lines
}

/// Parts no larger than `size` that cover a picture.
fn tiles(width: usize, height: usize, size: usize, shared: usize) -> Vec<Area> {
    let starts = |length: usize| {
        let last = length.saturating_sub(size);
        let mut starts: Vec<_> = (0..last).step_by(size - shared).collect();
        starts.push(last);
        starts
    };
    let across = starts(width);
    let tile = |x: usize, y: usize| Area { x1: x as f64, y1: y as f64, x2: (x + size).min(width) as f64, y2: (y + size).min(height) as f64 };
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
        assert_eq!(tiles(1920, 1080, 1920, 160), [area(0.0, 0.0, 1920.0, 1080.0)]);
        let four = tiles(3840, 2160, 1920, 160);
        assert_eq!(four.len(), 6);
        assert_eq!(four[1], area(1760.0, 0.0, 3680.0, 1920.0));
        assert_eq!(four[5], area(1920.0, 240.0, 3840.0, 2160.0));
    }

    #[test]
    fn a_line_over_two_tiles_is_one() {
        assert_eq!(joined(vec![area(0.0, 0.0, 90.0, 10.0), area(60.0, 1.0, 200.0, 11.0)]), [area(0.0, 0.0, 200.0, 11.0)]);
        // One below the other.
        assert_eq!(joined(vec![area(0.0, 0.0, 90.0, 10.0), area(0.0, 9.0, 90.0, 19.0)]).len(), 2);
    }

    #[test]
    fn a_line_is_where_the_model_is_sure() {
        let mut likely = vec![0.0; 960 * 640];
        let mut fill = |x: std::ops::Range<usize>, y: std::ops::Range<usize>, value: f32| {
            y.for_each(|y| likely[y * 960 + x.start..y * 960 + x.end].fill(value));
        };
        fill(100..200, 100..110, 0.9);
        fill(500..540, 500..510, 0.4);
        let found = lines(&likely, 960);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].x1 < 100.0 && found[0].x2 > 200.0 && found[0].height() < 40.0, "{found:?}");
    }

    #[test]
    fn letters_repeat_only_after_a_gap() {
        let letters = ["", "a", "b", " "];
        let raw: Vec<f32> = [1, 1, 0, 1, 3, 2, 3].iter().flat_map(|best| (0..letters.len()).map(move |i| if i == *best { 0.5 } else { 0.0 })).collect();
        assert_eq!(text(&raw, &letters), ("aa b".into(), 0.5));
        assert_eq!(text(&[], &letters), (String::new(), 0.0));
    }

    #[test]
    fn the_numbers_are_blue_first_and_filled_up() {
        let picture = Picture { width: 1, height: 1, pixels: vec![255, 0, 255] };
        assert_eq!(numbers(&picture, 2, 2, [0.5; 3], [0.5; 3]), [1.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_word_is_of_one_alphabet() {
        // The first of each is as the model read it.
        for (read, right) in [("33.0 МВ", "33.0 MB"), ("Сору оf taxes", "Copy of taxes"), ("Cмета", "Смета"), ("Отчёт за год с нами", "Отчёт за год с нами"), ("Сеть USB", "Сеть USB"), ("16 ГБ", "16 ГБ"), ("", "")] {
            assert_eq!(in_one_alphabet(read), right);
        }
    }

    #[test]
    fn a_few_short_lines_are_read_with_longer_ones() {
        let mut few = [160, 160, 320, 480];
        in_fewer_widths(&mut few);
        assert_eq!(few, [480; 4]);
        let mut many = [vec![160; 20], vec![320; 2]].concat();
        in_fewer_widths(&mut many);
        assert_eq!(many, [vec![160; 20], vec![320; 2]].concat());
    }

    #[test]
    fn lines_get_one_of_a_few_widths() {
        assert_eq!([(20, 20), (100, 20), (4000, 20)].map(|(w, h)| line_width(&Picture::new(w, h, 0), LINE_STEP)), [160, 320, WIDEST]);
    }
}
