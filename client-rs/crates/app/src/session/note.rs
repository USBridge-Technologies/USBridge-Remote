//! The figures of a stream, as a picture to draw over its own.

use std::sync::OnceLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use usbridge_stream::video::NOTE_SIZE;

static FONT: &[u8] = include_bytes!("../../ui/fonts/SplineSansMono.ttf");
const TEXT: f32 = 20.0;
const LINE: f32 = 28.0;
const PADDING: f32 = 16.0;
const RADIUS: f32 = 12.0;
/// As `Palette.sidebar`, which cannot be read here, a little see-through at
/// its fullest.
const GROUND: [u8; 3] = [0x15; 3];
const FULLEST: f32 = 0.92;
/// `Palette.text`.
const INK: [u8; 3] = [0xFF; 3];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Figures {
    pub streamer: String,
    pub codec: &'static str,
    pub fps: f64,
    pub size: (u32, u32),
    pub mbps: Option<f64>,
    pub rtt_ms: Option<u32>,
    pub loss: Option<f64>,
}

impl Figures {
    /// What is not known is left out.
    pub fn lines(&self) -> [String; 2] {
        let what = [self.streamer.as_str(), self.codec].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ");
        let first = [Some(what).filter(|w| !w.is_empty()), Some(format!("{:.0} FPS", self.fps)), Some(format!("{}×{}", self.size.0, self.size.1))];
        let second = [self.mbps.map(|m| format!("{m:.1} Mbps")), self.rtt_ms.map(|ms| format!("RTT {ms} ms")), self.loss.map(|l| format!("Loss {l:.1}%"))];
        [first, second].map(|parts| parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
    }
}

fn blend(pixel: &mut [u8], ink: [u8; 3], share: f32) {
    let under = f32::from(pixel[3]) / 255.0;
    let whole = share + under * (1.0 - share);
    if whole <= 0.0 {
        return;
    }
    for (channel, ink) in pixel.iter_mut().zip(ink) {
        *channel = ((f32::from(ink) * share + f32::from(*channel) * under * (1.0 - share)) / whole).round() as u8;
    }
    pixel[3] = (whole * 255.0).round() as u8;
}

/// How much of the pixel at a place is within a rounded box.
fn inside(x: f32, y: f32, (left, top, right, bottom): (f32, f32, f32, f32)) -> f32 {
    let (dx, dy) = ((left + RADIUS - x).max(x - right + RADIUS).max(0.0), (top + RADIUS - y).max(y - bottom + RADIUS).max(0.0));
    (RADIUS + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0)
}

/// Straight RGBA of `NOTE_SIZE`, with a box in the bottom right corner that is
/// as large as its text. `background` is in percent.
pub fn draw(lines: &[String], background: u32) -> Vec<u8> {
    static PARSED: OnceLock<FontRef> = OnceLock::new();
    let font = PARSED.get_or_init(|| FontRef::try_from_slice(FONT).expect("the app's own font"));
    let (width, height) = (NOTE_SIZE.0 as usize, NOTE_SIZE.1 as usize);
    let mut pixels = vec![0; width * height * 4];
    let long = |size: f32| {
        let font = font.as_scaled(PxScale::from(size));
        lines.iter().map(|l| l.chars().map(|c| font.h_advance(font.glyph_id(c))).sum::<f32>()).fold(0.0, f32::max)
    };
    let room = width as f32 - 2.0 * PADDING;
    // Smaller rather than cut off.
    let size = TEXT * (room / long(TEXT).max(1.0)).min(1.0);
    let (right, bottom) = (width as f32, height as f32);
    let (left, top) = (right - long(size).min(room) - 2.0 * PADDING, bottom - lines.len() as f32 * LINE - 2.0 * PADDING + (LINE - TEXT));
    for y in top.max(0.0) as usize..height {
        for x in left.max(0.0) as usize..width {
            let share = inside(x as f32 + 0.5, y as f32 + 0.5, (left, top, right, bottom)) * FULLEST * background.min(100) as f32 / 100.0;
            blend(&mut pixels[(y * width + x) * 4..][..4], GROUND, share);
        }
    }
    let scaled = font.as_scaled(PxScale::from(size));
    for (i, line) in lines.iter().enumerate() {
        let (mut x, y) = (left + PADDING, top + PADDING + scaled.ascent() + i as f32 * LINE);
        for c in line.chars() {
            let id = scaled.glyph_id(c);
            if let Some(shape) = font.outline_glyph(id.with_scale_and_position(PxScale::from(size), point(x, y))) {
                let corner = shape.px_bounds().min;
                shape.draw(|dx, dy, share| {
                    let (px, py) = (corner.x as i32 + dx as i32, corner.y as i32 + dy as i32);
                    if (0..width as i32).contains(&px) && (0..height as i32).contains(&py) {
                        blend(&mut pixels[(py as usize * width + px as usize) * 4..][..4], INK, share.min(1.0));
                    }
                });
            }
            x += scaled.h_advance(id);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_figures_are_left_out() {
        let figures = Figures { streamer: "USBridge Streamer".into(), codec: "H.265", fps: 47.8, size: (1920, 1080), mbps: Some(18.44), rtt_ms: Some(14), loss: Some(0.0) };
        assert_eq!(figures.lines(), ["USBridge Streamer H.265 · 48 FPS · 1920×1080", "18.4 Mbps · RTT 14 ms · Loss 0.0%"]);
        assert_eq!(Figures { rtt_ms: Some(3), ..Default::default() }.lines(), ["0 FPS · 0×0", "RTT 3 ms"]);
    }

    #[test]
    fn the_box_sits_in_the_corner_and_fades() {
        let at = |pixels: &[u8], x: u32, y: u32| pixels[((y * NOTE_SIZE.0 + x) * 4) as usize..][..4].to_vec();
        let text = ["18.4 Mbps · RTT 14 ms".to_owned()];
        let full = draw(&text, 100);
        assert_eq!(at(&full, 0, 0), [0; 4]);
        assert_eq!(at(&full, 639, 399)[3], 0, "round corners");
        assert_eq!(at(&full, 630, 380), [0x15, 0x15, 0x15, 235]);
        assert!(full.chunks(4).any(|p| p == [255; 4]), "text");
        let clear = draw(&text, 0);
        assert_eq!(at(&clear, 630, 380), [0; 4]);
        assert!(clear.chunks(4).any(|p| p[3] == 255), "only the text is left");
        // Longer than there is room for.
        draw(&["x".repeat(200)], 100);
    }
}
