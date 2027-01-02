use std::{io::Cursor, thread};

use crate::{Area, Error};

/// Rows of red, green and blue bytes.
#[derive(Clone, Default)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

fn byte(value: f32) -> u8 {
    (value + 0.5) as u8
}

fn gray([r, g, b]: [f32; 3]) -> u8 {
    byte(0.299 * r + 0.587 * g + 0.114 * b)
}

/// Lets every core work on some of the rows of `out`, each `row` long.
pub(crate) fn by_rows<T: Send>(out: &mut [T], row: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    if out.is_empty() || row == 0 {
        return;
    }
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    let rows = (out.len() / row).div_ceil(cores);
    thread::scope(|scope| {
        for (part, chunk) in out.chunks_mut(rows * row).enumerate() {
            let work = &work;
            scope.spawn(move || {
                for (i, line) in chunk.chunks_mut(row).enumerate() {
                    work(part * rows + i, line);
                }
            });
        }
    });
}

impl Picture {
    pub(crate) fn new(width: usize, height: usize, fill: u8) -> Self {
        Self { width, height, pixels: vec![fill; width * height * 3] }
    }

    /// `rgba` has rows without gaps.
    pub fn from_rgba(rgba: &[u8], width: usize, height: usize) -> Self {
        let mut picture = Self::new(width, height, 0);
        for (to, from) in picture.pixels.chunks_exact_mut(3).zip(rgba.chunks_exact(4)) {
            to.copy_from_slice(&from[..3]);
        }
        picture
    }

    pub fn from_png(png: &[u8]) -> Result<Self, Error> {
        let mut decoder = png::Decoder::new(Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| Error::Picture(e.to_string()))?;
        let mut bytes = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut bytes).map_err(|e| Error::Picture(e.to_string()))?;
        bytes.truncate(info.buffer_size());
        let color = |pixel: &[u8]| match *pixel {
            [r, g, b, ..] => [r, g, b],
            [gray, ..] => [gray; 3],
            [] => [0; 3],
        };
        let pixels = bytes.chunks_exact(info.color_type.samples()).flat_map(color).collect();
        Ok(Self { width: info.width as usize, height: info.height as usize, pixels })
    }

    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        // Somebody waits for it, and it does not go far.
        encoder.set_compression(png::Compression::Fast);
        encoder.write_header().and_then(|mut w| w.write_image_data(&self.pixels)).expect("written to memory");
        out
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The part of `area` that is inside.
    pub fn crop(&self, area: &Area) -> Self {
        let inside = |v: f64, size: usize| (v.max(0.0) as usize).min(size);
        let (x1, x2) = (inside(area.x1, self.width), inside(area.x2, self.width));
        let (y1, y2) = (inside(area.y1, self.height), inside(area.y2, self.height));
        if x2 <= x1 || y2 <= y1 {
            return Self::default();
        }
        let pixels = (y1..y2).flat_map(|y| &self.pixels[(y * self.width + x1) * 3..(y * self.width + x2) * 3]).copied().collect();
        Self { width: x2 - x1, height: y2 - y1, pixels }
    }

    /// Without the black bars a stream has where the desktop is of another
    /// shape. Bars are on both sides and about as wide.
    pub fn without_bars(self) -> Self {
        const DARK: u8 = 8;
        let dark = |x: usize, y: usize| self.pixels[(y * self.width + x) * 3..][..3].iter().all(|v| *v <= DARK);
        let row = |y: usize| (0..self.width).step_by(2).all(|x| dark(x, y));
        let column = |x: usize| (0..self.height).step_by(2).all(|y| dark(x, y));
        let bars = |size: usize, is_dark: &dyn Fn(usize) -> bool| {
            let before = (0..size / 2).take_while(|i| is_dark(*i)).count();
            let after = (0..size / 2).take_while(|i| is_dark(size - 1 - i)).count();
            let apart = before.abs_diff(after);
            let alike = before >= 4 && after >= 4 && (apart <= 4 || apart * 10 <= before.max(after));
            if alike { (before, size - after) } else { (0, size) }
        };
        let ((top, bottom), (left, right)) = (bars(self.height, &row), bars(self.width, &column));
        if (bottom - top, right - left) == (self.height, self.width) || bottom - top < 32 || right - left < 32 {
            return self;
        }
        self.crop(&Area { x1: left as f64, y1: top as f64, x2: right as f64, y2: bottom as f64 })
    }

    pub(crate) fn resize(&self, width: usize, height: usize) -> Self {
        self.resize_as(width, height, |_, _, pixel| pixel)
    }

    /// `seen` says what the pixel of a place is taken for.
    fn resize_as(&self, width: usize, height: usize, seen: impl Fn(usize, usize, [f32; 3]) -> [f32; 3] + Sync) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut out = Self::new(width, height, 0);
        if self.is_empty() {
            return out;
        }
        // Between which two it lies, and how close to the second.
        let between = |i: usize, size: usize, of: usize| {
            let at = ((i as f32 + 0.5) * of as f32 / size as f32 - 0.5).max(0.0);
            let first = (at as usize).min(of - 1);
            (first, (first + 1).min(of - 1), at - first as f32)
        };
        let columns: Vec<_> = (0..width).map(|x| between(x, width, self.width)).collect();
        by_rows(&mut out.pixels, width * 3, |y, line| {
            let (above, below, down) = between(y, height, self.height);
            let at = |x: usize, y: usize| {
                let pixel = &self.pixels[(y * self.width + x) * 3..][..3];
                seen(x, y, [f32::from(pixel[0]), f32::from(pixel[1]), f32::from(pixel[2])])
            };
            for (pixel, (left, right, along)) in line.chunks_exact_mut(3).zip(&columns) {
                let corners = [at(*left, above), at(*right, above), at(*left, below), at(*right, below)];
                for (c, value) in pixel.iter_mut().enumerate() {
                    let [a, b, d, e] = corners.map(|corner| corner[c]);
                    let (top, bottom) = (a + (b - a) * along, d + (e - d) * along);
                    *value = byte(top + (bottom - top) * down);
                }
            }
        });
        out
    }

    /// No wider than `width`. Every pixel counts, so small letters stay
    /// readable.
    pub fn smaller(&self, width: usize) -> Self {
        if self.width <= width || width == 0 {
            return self.clone();
        }
        let height = (self.height * width / self.width).max(1);
        let mut out = Self::new(width, height, 0);
        let columns: Vec<_> = (0..width).map(|x| (x * self.width / width, (x + 1) * self.width / width)).collect();
        by_rows(&mut out.pixels, width * 3, |y, line| {
            let (top, bottom) = (y * self.height / height, ((y + 1) * self.height / height).max(y * self.height / height + 1));
            for (pixel, (left, right)) in line.chunks_exact_mut(3).zip(&columns) {
                let mut sums = [0u32; 3];
                for row in top..bottom {
                    for from in self.pixels[(row * self.width + left) * 3..(row * self.width + right) * 3].chunks_exact(3) {
                        sums.iter_mut().zip(from).for_each(|(sum, v)| *sum += u32::from(*v));
                    }
                }
                let count = ((bottom - top) * (right - left)) as u32;
                pixel.iter_mut().zip(sums).for_each(|(value, sum)| *value = ((sum + count / 2) / count) as u8);
            }
        });
        out
    }

    pub(crate) fn gray(&self) -> Vec<u8> {
        let mut out = vec![0; self.width * self.height];
        by_rows(&mut out, self.width, |y, line| {
            let row = self.pixels[y * self.width * 3..].chunks_exact(3);
            line.iter_mut().zip(row).for_each(|(to, p)| *to = gray([f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]));
        });
        out
    }

    /// Fits it into a gray square, and tells how to get back.
    #[cfg(test)]
    pub(crate) fn boxed(&self, size: usize) -> (Self, Boxed) {
        self.boxed_as(size, |width, height| self.resize(width, height))
    }

    /// As `clearer(true)` and then `boxed`, without the work on all the pixels
    /// that do not get into the box.
    pub(crate) fn boxed_clearer(&self, size: usize) -> (Self, Boxed) {
        let curves = Curves::of(&self.gray(), self.width);
        let clear = |x: usize, y: usize, pixel: [f32; 3]| {
            let was = gray(pixel);
            let gain = if was > 1 { f32::from(curves.at(x, y, was)) / f32::from(was) } else { 1.0 };
            pixel.map(|v| f32::from(byte(v * gain)))
        };
        self.boxed_as(size, |width, height| self.resize_as(width, height, clear))
    }

    fn boxed_as(&self, size: usize, resized: impl FnOnce(usize, usize) -> Self) -> (Self, Boxed) {
        let scale = (size as f64 / self.height as f64).min(size as f64 / self.width as f64);
        let fit = |v: usize| ((v as f64 * scale + 0.5) as usize).clamp(1, size);
        let small = resized(fit(self.width), fit(self.height));
        let (left, top) = ((size - small.width) / 2, (size - small.height) / 2);
        let mut out = Self::new(size, size, 114);
        for (y, line) in small.pixels.chunks_exact(small.width * 3).enumerate() {
            out.pixels[((y + top) * size + left) * 3..][..line.len()].copy_from_slice(line);
        }
        (out, Boxed { scale, left: left as f64, top: top as f64 })
    }

    /// What the models take: all red, then all green, then all blue.
    pub(crate) fn planes(&self, out: &mut Vec<f32>) {
        for c in 0..3 {
            out.extend(self.pixels.iter().skip(c).step_by(3).map(|v| f32::from(*v) / 255.0));
        }
    }

    /// Light and dark evened out in each of 8 by 8 parts, which brings out
    /// what is faint. Keeps the colours only where asked.
    #[cfg(test)]
    pub(crate) fn clearer(&self, colors: bool) -> Self {
        let gray = self.gray();
        let curves = Curves::of(&gray, self.width);
        let mut out = self.clone();
        by_rows(&mut out.pixels, self.width * 3, |y, line| {
            for (x, pixel) in line.chunks_exact_mut(3).enumerate() {
                let was = gray[y * self.width + x];
                let now = curves.at(x, y, was);
                let gain = if was > 1 { f32::from(now) / f32::from(was) } else { 1.0 };
                for value in pixel {
                    *value = if colors { byte(f32::from(*value) * gain) } else { now };
                }
            }
        });
        out
    }
}

pub(crate) struct Boxed {
    scale: f64,
    left: f64,
    top: f64,
}

impl Boxed {
    pub(crate) fn original(&self, a: &Area) -> Area {
        let (x, y) = (|v: f64| (v - self.left) / self.scale, |v: f64| (v - self.top) / self.scale);
        Area { x1: x(a.x1), y1: y(a.y1), x2: x(a.x2), y2: y(a.y2) }
    }
}

/// Contrast limited adaptive histogram equalisation, limit 2: what becomes of
/// each gray in each part of a picture.
struct Curves {
    curves: Vec<[u8; 256]>,
    /// Between the middles of which two parts each column and row lies.
    columns: Vec<(usize, usize, f32)>,
    rows: Vec<(usize, usize, f32)>,
}

impl Curves {
    const PARTS: usize = 8;

    fn of(gray: &[u8], width: usize) -> Self {
        const PARTS: usize = Curves::PARTS;
        const LIMIT: usize = 2;
        let height = gray.len() / width.max(1);
        let (across, down) = (width.div_ceil(PARTS), height.div_ceil(PARTS));
        let mut curves = vec![[0u8; 256]; PARTS * PARTS];
        by_rows(&mut curves, PARTS, |py, line| {
            for (px, curve) in line.iter_mut().enumerate() {
                let mut counts = [0usize; 256];
                let (from, to) = ((px * across).min(width), ((px + 1) * across).min(width));
                for y in py * down..((py + 1) * down).min(height) {
                    for value in &gray[y * width + from..y * width + to] {
                        counts[usize::from(*value)] += 1;
                    }
                }
                let all: usize = counts.iter().sum();
                if all == 0 {
                    *curve = std::array::from_fn(|i| i as u8);
                    continue;
                }
                let most = (LIMIT * all / 256).max(1);
                let excess: usize = counts.iter().map(|c| c.saturating_sub(most)).sum();
                let mut sum = 0;
                for (i, count) in counts.iter().enumerate() {
                    sum += (*count).min(most) + excess / 256 + usize::from(i < excess % 256);
                    curve[i] = byte(sum as f32 * 255.0 / all as f32);
                }
            }
        });
        let between = |at: usize, part: usize| {
            let place = at as f32 / part as f32 - 0.5;
            let first = (place.max(0.0) as usize).min(PARTS - 1);
            (first, (first + 1).min(PARTS - 1), (place - first as f32).clamp(0.0, 1.0))
        };
        Self { curves, columns: (0..width).map(|x| between(x, across)).collect(), rows: (0..height).map(|y| between(y, down)).collect() }
    }

    fn at(&self, x: usize, y: usize, was: u8) -> u8 {
        let ((left, right, along), (above, below, lower)) = (self.columns[x], self.rows[y]);
        let curve = |py: usize, px: usize| f32::from(self.curves[py * Self::PARTS + px][usize::from(was)]);
        let mix = |py: usize| curve(py, left) + (curve(py, right) - curve(py, left)) * along;
        let (top, bottom) = (mix(above), mix(below));
        byte(top + (bottom - top) * lower)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(width: usize, height: usize) -> Picture {
        let mut p = Picture::new(width, height, 0);
        for (i, v) in p.pixels.iter_mut().enumerate() {
            *v = 20 + (i / 3 % width * 200 / width) as u8;
        }
        p
    }

    #[test]
    fn a_picture_survives_png_and_keeps_its_place_in_a_box() {
        let picture = gradient(200, 100);
        let back = Picture::from_png(&picture.to_png()).unwrap();
        assert!((back.width, back.height) == (200, 100) && back.pixels == picture.pixels);
        assert!(Picture::from_png(b"no picture").is_err());
        let (square, place) = picture.boxed(640);
        assert!(square.width == 640 && square.pixels[0] == 114);
        // Twice its size would be 400 high; it is 640 wide, so 320 high.
        let whole = place.original(&Area { x1: 0.0, y1: 160.0, x2: 640.0, y2: 480.0 });
        assert_eq!(whole, Area { x1: 0.0, y1: 0.0, x2: 200.0, y2: 100.0 });
    }

    #[test]
    fn a_smaller_one_is_the_mean() {
        let mut picture = Picture::new(6, 3, 0);
        picture.pixels.chunks_exact_mut(3).enumerate().filter(|(i, _)| i % 6 >= 3).for_each(|(_, p)| p.fill(90));
        picture.pixels[..3].fill(9);
        let small = picture.smaller(2);
        assert_eq!((small.width, small.height, small.pixels), (2, 1, vec![1, 1, 1, 90, 90, 90]));
        assert_eq!(picture.smaller(10).pixels, picture.pixels);
    }

    #[test]
    fn bars_go_and_dark_windows_stay() {
        let mut padded = Picture::new(200, 120, 0);
        for y in 10..110 {
            padded.pixels[y * 600..(y + 1) * 600].fill(90);
        }
        let desktop = padded.clone().without_bars();
        assert_eq!((desktop.width, desktop.height), (200, 100));
        // Dark on one side only.
        padded.pixels[..10 * 600].fill(90);
        assert_eq!(padded.without_bars().height, 120);
    }

    #[test]
    fn what_is_cleared_in_a_box_is_what_it_was_before() {
        let mut picture = gradient(333, 187);
        picture.pixels.iter_mut().enumerate().for_each(|(i, v)| *v = v.wrapping_add((i * i % 91) as u8));
        for size in [64, 640] {
            assert!(picture.boxed_clearer(size).0.pixels == picture.clearer(true).boxed(size).0.pixels, "{size}");
        }
    }

    #[test]
    fn faint_things_stand_out() {
        let mut faint = Picture::new(160, 160, 100);
        for (i, pixel) in faint.pixels.chunks_exact_mut(3).enumerate() {
            pixel.fill(if i / 4 % 2 == 0 { 100 } else { 110 });
        }
        let clear = faint.clearer(false);
        let range = |p: &Picture| p.pixels.iter().max().unwrap() - p.pixels.iter().min().unwrap();
        assert!(range(&clear) > range(&faint), "{} {}", range(&clear), range(&faint));
    }
}
