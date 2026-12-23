//! A whole frame: the drive, what is known of the frames above and below it,
//! and the time it was drawn at as bars a computer can read.

use crate::{paint::{Color, Paint, rgb, text_width}, road::Drive, scene::Scene};

/// Places are told on a picture of this size.
const REFERENCE: (f64, f64) = (1920.0, 1080.0);
const TOP: f64 = 42.0;
const BELOW: f64 = 964.0;
const BARS: (f64, f64) = (1032.0, 1076.0);
const MARGIN: f64 = 20.0;
const CELLS: usize = 37;
const REMEMBERED: usize = 120;

/// White cells of the bars: 1010, the time in tenths of a millisecond as 32
/// bits with the highest first, and 1. The client finds them by their first
/// and last white dot. Do not change it: `bench_frames.c` of the client reads it.
fn cells(micros: u64) -> [bool; CELLS] {
    let time = (micros / 100) as u32;
    let mut cells = [false; CELLS];
    (cells[0], cells[2], cells[CELLS - 1]) = (true, true, true);
    for (n, cell) in cells[4..36].iter_mut().enumerate() {
        *cell = time >> (31 - n) & 1 == 1;
    }
    cells
}

/// Left, top, right and bottom of a cell.
fn cell(n: usize, width: f64, height: f64) -> [f64; 4] {
    let edge = |n: usize| ((MARGIN + n as f64 * (REFERENCE.0 - 2.0 * MARGIN) / CELLS as f64) * width / REFERENCE.0).round();
    let [top, bottom] = [BARS.0, BARS.1].map(|y| (y * height / REFERENCE.1).round());
    [edge(n), top, edge(n + 1), bottom]
}

/// What it says at the top, and how much there is to draw.
#[derive(Debug, Clone)]
pub struct Task {
    pub fps: u32,
    pub plate: String,
}

pub struct Frames {
    task: Task,
    drive: Drive,
    start: Option<u64>,
    last: u64,
    count: u64,
    /// Milliseconds between frames: evened out, and of the last ones.
    usual: f64,
    took: [f64; REMEMBERED],
    late: u32,
}

impl Frames {
    pub fn new(task: Task) -> Self {
        let expected = 1000.0 / f64::from(task.fps);
        Self { task, drive: Drive::new(), start: None, last: 0, count: 0, usual: expected, took: [expected; REMEMBERED], late: 0 }
    }

    fn note(&mut self, micros: u64) {
        let took = micros.saturating_sub(self.last) as f64 / 1000.0;
        if self.count > 0 && took > 0.0 && took < 500.0 {
            self.usual = self.usual * 0.92 + took * 0.08;
            self.took.rotate_left(1);
            self.took[REMEMBERED - 1] = took;
            if self.count > 10 && took > 1500.0 / f64::from(self.task.fps) {
                self.late += 1;
            }
        }
        self.last = micros;
        self.count += 1;
    }

    /// `micros` is the time since 1970.
    pub fn draw(&mut self, paint: &mut Paint, (width, height): (u32, u32), micros: u64) {
        paint.clear();
        if width == 0 || height == 0 {
            return;
        }
        self.note(micros);
        let time = micros.saturating_sub(*self.start.get_or_insert(micros)) as f64 / 1e6;
        self.drive.advance(time);
        let (w, h) = (f64::from(width), f64::from(height));
        let [top, below] = [TOP, BELOW].map(|y| (y * h / REFERENCE.1).round());
        Scene { paint, width: w, top, bottom: below }.draw(&self.drive, time, &self.task.plate);
        self.above(paint, (width, height), top);
        self.below(paint, (w, h), below, micros);
        // Last, and nothing but black and white.
        for (n, white) in cells(micros).into_iter().enumerate() {
            let [left, top, right, bottom] = cell(n, w, h);
            paint.rect((left, top), (right, bottom), if white { rgb(255, 255, 255) } else { rgb(0, 0, 0) });
        }
    }

    fn above(&self, paint: &mut Paint, (width, height): (u32, u32), bottom: f64) {
        let (w, h) = (f64::from(width), f64::from(height));
        paint.rect((0.0, 0.0), (w, bottom), rgb(8, 8, 16));
        paint.rect((0.0, bottom - 2.0), (w, bottom), Color(0, 210, 255, 190));
        let (size, pad) = letters(w, h);
        let y = (bottom as i64 - 7 * size) / 2;
        let name = "USBRIDGE BENCHMARK";
        paint.text(name, (pad, y), size, 0, rgb(220, 240, 255));
        let facts = format!("{width}x{height} @ {} FPS | ACTUAL: {:.1} FPS | FRAME: {:.1} ms | STREAMER: {}", self.task.fps, 1000.0 / self.usual, self.usual, self.task.plate);
        let x = width as i64 - pad - text_width(&facts, size, 0);
        if x > pad + text_width(name, size, 0) {
            paint.text(&facts, (x, y), size, 0, rgb(0, 230, 255));
        }
    }

    fn below(&self, paint: &mut Paint, (w, h): (f64, f64), top: f64, micros: u64) {
        paint.rect((0.0, top), (w, h), rgb(0, 0, 0));
        let (size, pad) = letters(w, h);
        let up = |y: f64| (y * h / REFERENCE.1).round();
        let least = self.took.iter().copied().fold(f64::INFINITY, f64::min);
        let most = self.took.iter().copied().fold(0.0, f64::max);
        let day = micros / 1000 % 86_400_000;
        let time = format!("{:02}:{:02}:{:02}.{:03}", day / 3_600_000, day / 60_000 % 60, day / 1000 % 60, day % 1000);
        let first = format!("FRAME: {:08} | UTC: {time} | JITTER: {:4.1} ms | LATE: {}", self.count, most - least, self.late);
        let second = format!("FT: {:4.1} ms | MIN/MAX: {least:4.1} / {most:4.1} ms | FPS: {:5.1}", self.usual, 1000.0 / self.usual);
        let y = (top + up(10.0)) as i64;
        paint.text(&first, (pad, y), size, 0, rgb(215, 230, 242));
        paint.text(&second, (pad, y + 7 * size + up(10.0) as i64), size, 0, rgb(0, 225, 255));
        self.graph(paint, [(w * 0.52).trunc(), top + up(4.0), w - pad as f64, top + up(64.0)], most);
    }

    /// How long the last frames took.
    fn graph(&self, paint: &mut Paint, [left, top, right, bottom]: [f64; 4], most: f64) {
        let (width, height) = (right - left, bottom - top);
        if width <= 40.0 || height <= 12.0 {
            return;
        }
        paint.rect((left, top), (right, bottom), rgb(0, 110, 138));
        paint.rect((left + 1.0, top + 1.0), (right - 1.0, bottom - 1.0), rgb(10, 14, 24));
        let expected = 1000.0 / f64::from(self.task.fps);
        let usual = (expected * 2.2).max(20.0);
        let full = if most > usual { (most * 1.15).min(60.0) } else { usual };
        for (n, took) in self.took.iter().enumerate() {
            let x = |n: usize| (left + 2.0 + n as f64 * (width - 4.0) / REMEMBERED as f64).trunc();
            let tall = ((took / full).min(1.0) * (height - 2.0)).round().max(1.0);
            let color = if *took > expected * 1.6 { Color(255, 65, 110, 220) } else { Color(0, 220, 255, 195) };
            paint.rect((x(n), bottom - 1.0 - tall), (x(n + 1), bottom - 1.0), color);
        }
        let line = bottom - (expected / full * height).round();
        paint.rect((left + 1.0, line), (right - 1.0, line + 1.0), Color(80, 255, 160, 110));
    }
}

/// The size of a letter's dots, and how far text stays from the edge.
fn letters(w: f64, h: f64) -> (i64, i64) {
    ((2.0 * h / REFERENCE.1).round().max(1.0) as i64, (20.0 * w / REFERENCE.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::Sheet;

    /// How the client reads it: from the first to the last white dot of a row.
    fn read(paint: &Paint, width: u32, height: u32) -> u32 {
        let y = (height * 976 / 1000) as f32 + 0.5;
        let last = &paint.vertices[paint.vertices.len() - CELLS * 6..];
        let mut row = vec![0_u8; width as usize];
        for rect in last.chunks(6) {
            let (from, to) = (rect[0].at, rect[2].at);
            assert!(from[1] < y && y < to[1], "the client reads another row");
            assert!(matches!(rect[0].color, [0, 0, 0, 255] | [255, 255, 255, 255]));
            row[from[0] as usize..to[0] as usize].fill(rect[0].color[0]);
        }
        let first = row.iter().position(|c| *c > 0).unwrap() as f64;
        let end = row.iter().rposition(|c| *c > 0).unwrap() as f64 + 1.0;
        let at = |n: usize| row[(first + (end - first) * (n as f64 + 0.5) / CELLS as f64) as usize] > 0;
        assert_eq!([0, 1, 2, 3, 36].map(at), [true, false, true, false, true]);
        (4..36).fold(0, |all, n| all << 1 | u32::from(at(n)))
    }

    #[test]
    fn the_client_can_read_the_time() {
        let micros = 1_794_159_000_123_400;
        for (width, height) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160), (1366, 768)] {
            let mut paint = Paint::default();
            Frames::new(Task { fps: 120, plate: "USBRIDGE".into() }).draw(&mut paint, (width, height), micros);
            assert_eq!(read(&paint, width, height), (micros / 100) as u32, "{width}x{height}");
            assert_eq!(paint.batches.last().unwrap().sheet, Sheet::Plain);
        }
    }

    #[test]
    fn late_frames_are_counted() {
        let mut frames = Frames::new(Task { fps: 100, plate: String::new() });
        for n in 0..50 {
            frames.note(1_000_000 + n * 10_000 + if n > 30 { 20_000 } else { 0 });
        }
        assert_eq!((frames.count, frames.late), (50, 1));
        assert!((frames.usual - 10.0).abs() < 1.0);
    }
}
