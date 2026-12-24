use crate::{Area, Icon, Picture, Screen, Text};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];
const LINE: i32 = 2;

/// 0 to F, five by seven, a row to a byte.
const DIGITS: [[u8; 7]; 16] = [
    [14, 17, 19, 21, 25, 17, 14], [4, 12, 4, 4, 4, 4, 14], [14, 17, 1, 2, 4, 8, 31], [31, 2, 4, 2, 1, 17, 14],
    [2, 6, 10, 18, 31, 2, 2], [31, 16, 30, 1, 1, 17, 14], [6, 8, 16, 30, 17, 17, 14], [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14], [14, 17, 17, 15, 1, 2, 12], [14, 17, 17, 31, 17, 17, 17], [30, 17, 17, 30, 17, 17, 30],
    [14, 17, 16, 16, 16, 17, 14], [28, 18, 17, 17, 17, 18, 28], [31, 16, 16, 30, 16, 16, 31], [31, 16, 16, 30, 16, 16, 16],
];

struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: i32,
    height: i32,
    /// Bytes of a pixel.
    depth: usize,
}

impl Canvas<'_> {
    fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: [u8; 4]) {
        let (x1, x2) = (x.clamp(0, self.width) as usize, (x + width).clamp(0, self.width) as usize);
        for y in y.clamp(0, self.height)..(y + height).clamp(0, self.height) {
            let row = y as usize * self.width as usize;
            for pixel in self.pixels[(row + x1) * self.depth..(row + x2.max(x1)) * self.depth].chunks_exact_mut(self.depth) {
                pixel.copy_from_slice(&color[..self.depth]);
            }
        }
    }

    fn outline(&mut self, a: &Area, color: [u8; 4]) {
        let (x, y) = (a.x1 as i32, a.y1 as i32);
        let (width, height) = (a.x2 as i32 - x, a.y2 as i32 - y);
        self.fill(x, y, width, LINE, color);
        self.fill(x, y + height - LINE, width, LINE, color);
        self.fill(x, y, LINE, height, color);
        self.fill(x + width - LINE, y, LINE, height, color);
    }

    /// Above the area, or inside it at the top of the picture.
    fn name(&mut self, id: &str, a: &Area) {
        const DOT: i32 = 2;
        const ADVANCE: i32 = 6 * DOT;
        const HEIGHT: i32 = 7 * DOT + 4;
        if id.is_empty() {
            return;
        }
        let (x, y) = ((a.x1 as i32).max(0), a.y1 as i32);
        let y = if y < HEIGHT { y } else { y - HEIGHT };
        self.fill(x, y, id.len() as i32 * ADVANCE + 2, HEIGHT, BLACK);
        for (i, digit) in id.chars().filter_map(|c| c.to_digit(16)).enumerate() {
            for (row, bits) in DIGITS[digit as usize].iter().enumerate() {
                for column in (0..5).filter(|c| bits & (16 >> c) != 0) {
                    self.fill(x + 2 + i as i32 * ADVANCE + column * DOT, y + 2 + row as i32 * DOT, DOT, DOT, WHITE);
                }
            }
        }
    }

    fn elements(&mut self, icons: &[Icon], text: &[Text]) {
        let icons = icons.iter().map(|i| (&i.id, &i.bbox, RED));
        for (id, area, color) in icons.chain(text.iter().map(|t| (&t.id, &t.bbox, GREEN))) {
            self.outline(area, color);
            self.name(id, area);
        }
    }
}

/// A copy with everything found drawn in it.
pub fn marked(picture: &Picture, screen: &Screen) -> Picture {
    let mut out = picture.clone();
    let mut canvas = Canvas { width: out.width as i32, height: out.height as i32, depth: 3, pixels: &mut out.pixels };
    canvas.elements(&screen.icons, &screen.text);
    out
}

/// Only what was found, with nothing around it: red, green, blue and alpha.
pub fn overlay(icons: &[Icon], text: &[Text], width: u32, height: u32) -> Vec<u8> {
    let mut pixels = vec![0; width as usize * height as usize * 4];
    Canvas { pixels: &mut pixels, width: width as i32, height: height as i32, depth: 4 }.elements(icons, text);
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_get_a_frame_and_a_name_and_nothing_else_changes() {
        let icon = Icon { id: "0F".into(), bbox: Area { x1: 40.0, y1: 40.0, x2: 80.0, y2: 70.0 }, ..Icon::default() };
        // Partly outside.
        let line = Text { bbox: Area { x1: -5.0, y1: 5.0, x2: 500.0, y2: 20.0 }, ..Text::default() };
        let drawn = overlay(&[icon], &[line], 120, 90);
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&drawn[(y * 120 + x) * 4..][..4]).unwrap();
        assert_eq!((at(40, 41), at(60, 55), at(60, 5)), (RED, [0; 4], GREEN));
        assert_eq!(at(41, 23), BLACK, "its name is above it");
        assert!(drawn.chunks_exact(4).any(|p| p == WHITE));
    }
}
