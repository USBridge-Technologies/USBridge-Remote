//! One frame as triangles and lines, before a graphics card sees it.

use crate::font::{GLYPH, glyph};

/// Red, green, blue and how much covers what is behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8, pub u8);

pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color(r, g, b, 255)
}

impl Color {
    pub fn alpha(self, alpha: f64) -> Self {
        // Beyond the ends it stays at them.
        Self(self.0, self.1, self.2, alpha as u8)
    }

    pub fn towards(self, other: Self, part: f64) -> Self {
        let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * part.clamp(0.0, 1.0)) as u8;
        Self(mix(self.0, other.0), mix(self.1, other.1), mix(self.2, other.2), mix(self.3, other.3))
    }
}

/// Where the color comes from: plain, or a picture tinted with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    Plain,
    Night,
    Day,
    Objects,
    Traffic,
    Player,
}

impl Sheet {
    pub const PICTURES: [(Self, &[u8]); 5] = [
        (Self::Night, include_bytes!("../assets/ambient.png")),
        (Self::Day, include_bytes!("../assets/ambient_day.png")),
        (Self::Objects, include_bytes!("../assets/objects.png")),
        (Self::Traffic, include_bytes!("../assets/traffic.png")),
        (Self::Player, include_bytes!("../assets/player.png")),
    ];

    fn size(self) -> (f64, f64) {
        match self {
            Self::Plain => (1.0, 1.0),
            Self::Night | Self::Day => (1320.0, 2048.0),
            Self::Objects => (1500.0, 1350.0),
            Self::Traffic => (1600.0, 440.0),
            Self::Player => (1600.0, 750.0),
        }
    }
}

/// A part of a sheet: x, y, width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut(pub f64, pub f64, pub f64, pub f64);

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub at: [f32; 2],
    pub from: [f32; 2],
    pub color: [u8; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Batch {
    pub sheet: Sheet,
    pub lines: bool,
    pub count: usize,
}

type Point = (f64, f64);

/// All places are in pixels from the top left corner, and on whole ones: the
/// same frame looks the same each time.
#[derive(Default)]
pub struct Paint {
    pub vertices: Vec<Vertex>,
    pub batches: Vec<Batch>,
}

impl Paint {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.batches.clear();
    }

    fn add(&mut self, sheet: Sheet, lines: bool, new: &[Vertex]) {
        match self.batches.last_mut() {
            Some(last) if last.sheet == sheet && last.lines == lines => last.count += new.len(),
            _ => self.batches.push(Batch { sheet, lines, count: new.len() }),
        }
        self.vertices.extend_from_slice(new);
    }

    fn plain((x, y): Point, Color(r, g, b, a): Color) -> Vertex {
        Vertex { at: [x.round() as f32, y.round() as f32], from: [0.5, 0.5], color: [r, g, b, a] }
    }

    fn four(&mut self, sheet: Sheet, [a, b, c, d]: [Vertex; 4]) {
        self.add(sheet, false, &[a, b, c, a, c, d]);
    }

    pub fn quad(&mut self, corners: [Point; 4], color: Color) {
        self.four(Sheet::Plain, corners.map(|p| Self::plain(p, color)));
    }

    /// From its left upper to its right lower corner.
    pub fn rect(&mut self, (x0, y0): Point, (x1, y1): Point, color: Color) {
        self.quad([(x0, y0), (x1, y0), (x1, y1), (x0, y1)], color);
    }

    pub fn fade(&mut self, (x0, y0): Point, (x1, y1): Point, top: Color, bottom: Color) {
        self.four(Sheet::Plain, [Self::plain((x0, y0), top), Self::plain((x1, y0), top), Self::plain((x1, y1), bottom), Self::plain((x0, y1), bottom)]);
    }

    pub fn triangle(&mut self, corners: [Point; 3], color: Color) {
        self.add(Sheet::Plain, false, &corners.map(|p| Self::plain(p, color)));
    }

    pub fn line(&mut self, from: Point, to: Point, color: Color) {
        self.add(Sheet::Plain, true, &[Self::plain(from, color), Self::plain(to, color)]);
    }

    pub fn picture(&mut self, sheet: Sheet, cut: Cut, (x, y): Point, (width, height): Point, tint: Color) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let (w, h) = sheet.size();
        let corner = |right: f64, down: f64| Vertex {
            from: [((cut.0 + cut.2 * right) / w) as f32, ((cut.1 + cut.3 * down) / h) as f32],
            ..Self::plain((x + width * right, y + height * down), tint)
        };
        self.four(sheet, [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]);
    }

    /// `size` is that of one dot of a letter, `bold` how much wider it is.
    pub fn text(&mut self, text: &str, (x, y): (i64, i64), size: i64, bold: i64, color: Color) {
        for (n, letter) in text.bytes().enumerate() {
            let left = x + n as i64 * (6 * size + bold);
            for (down, dots) in glyph(letter).into_iter().enumerate() {
                for right in (0..GLYPH.0).filter(|right| dots & (1 << (GLYPH.0 - 1 - right)) != 0) {
                    let at = ((left + right * size) as f64, (y + down as i64 * size) as f64);
                    self.rect(at, (at.0 + (size + bold) as f64, at.1 + size as f64), color);
                }
            }
        }
    }
}

pub fn text_width(text: &str, size: i64, bold: i64) -> i64 {
    (text.len() as i64 * (6 * size + bold) - size).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_kind_goes_together() {
        let mut paint = Paint::default();
        paint.rect((0.0, 0.0), (2.4, 2.6), rgb(1, 2, 3));
        paint.triangle([(0.0, 0.0), (1.0, 0.0), (1.0, 1.0)], rgb(1, 2, 3));
        paint.line((0.0, 0.0), (1.0, 1.0), rgb(1, 2, 3));
        paint.picture(Sheet::Player, Cut(800.0, 0.0, 800.0, 750.0), (0.0, 0.0), (4.0, 4.0), rgb(255, 255, 255));
        assert_eq!(paint.batches.iter().map(|b| (b.sheet, b.lines, b.count)).collect::<Vec<_>>(), [(Sheet::Plain, false, 9), (Sheet::Plain, true, 2), (Sheet::Player, false, 6)]);
        assert_eq!((paint.vertices[2].at, paint.vertices[11].from), ([2.0, 3.0], [0.5, 0.0]));
    }

    #[test]
    fn the_pictures_have_the_sizes_the_cuts_are_for() {
        for (sheet, picture) in Sheet::PICTURES {
            let info = png::Decoder::new(picture).read_info().unwrap();
            assert_eq!((f64::from(info.info().width), f64::from(info.info().height)), sheet.size(), "{sheet:?}");
        }
    }

    #[test]
    fn a_color_stays_a_color() {
        assert_eq!(rgb(0, 100, 200).towards(rgb(100, 0, 200), 0.5), rgb(50, 50, 200));
        assert_eq!((rgb(1, 1, 1).alpha(300.0).3, rgb(1, 1, 1).alpha(-3.0).3), (255, 0));
    }
}
