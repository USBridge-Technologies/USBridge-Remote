//! The net graph: the figures of a stream and their recent history, as a
//! picture to draw over its own. After the Go client's `net_graph.go`.

use std::{collections::VecDeque, sync::OnceLock};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use usbridge_stream::video::NOTE_SIZE;

static FONT: &[u8] = include_bytes!("../../../ui/ui/fonts/SplineSansMono.ttf");
const TEXT: f32 = 24.0;
const MARGIN: f32 = 12.0;
const GAP: usize = 8;
/// One sample a column, as wide as the graphs.
pub const HISTORY: usize = NOTE_SIZE.0 as usize - 2 * MARGIN as usize;
/// Samples the bitrate and frame rate are averaged over: a second.
const WINDOW: usize = 10;

/// The wash at the fullest background; only enough to read the text over a
/// bright picture.
const WASH: f32 = 0.55;
const TEXT_COLOR: [u8; 4] = [0x9A, 0xFF, 0x6E, 0xFF];
const DIM: [u8; 4] = [0x6A, 0x8A, 0x62, 0xC0];
const GOOD: [u8; 4] = [0x4A, 0xFF, 0x5A, 0xFF];
const WARN: [u8; 4] = [0xFF, 0xD8, 0x2A, 0xFF];
const BAD: [u8; 4] = [0xFF, 0x3A, 0x2A, 0xFF];
const OUTLINE: [u8; 4] = [0, 0, 0, 235];

/// One tick of the graph, about a tenth of a second.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sample {
    pub rtt_ms: Option<f32>,
    pub rtt_spread_ms: f32,
    pub jitter_ms: f32,
    pub buffer_ms: f32,
    pub host_ms: f32,
    /// Packets in this tick.
    pub video: u32,
    pub correction: u32,
    pub recovered: u32,
    pub failed: u32,
    pub invalid: u32,
    /// Frames drawn in this tick, and how long it was.
    pub frames: u32,
    pub seconds: f32,
    pub decode_ms: Option<f32>,
    /// Bytes of video in this tick.
    pub bytes: Option<u64>,
}

impl Sample {
    /// Recovered packets count: they did not arrive.
    pub fn loss(&self) -> f32 {
        let all = self.video + self.correction;
        if all == 0 { 0.0 } else { (self.recovered + self.failed + self.invalid) as f32 / all as f32 * 100.0 }
    }
}

/// What is known of a stream, and its last samples.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Graph {
    pub streamer: String,
    pub codec: &'static str,
    pub size: (u32, u32),
    /// The GPUs of the host and of this computer.
    pub encoder: String,
    pub decoder: String,
    pub samples: VecDeque<Sample>,
}

impl Graph {
    pub fn push(&mut self, sample: Sample) {
        if self.samples.len() == HISTORY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }

    fn recent(&self) -> impl Iterator<Item = &Sample> {
        self.samples.iter().skip(self.samples.len().saturating_sub(WINDOW))
    }

    pub fn fps(&self) -> f64 {
        let (frames, seconds) = self.recent().fold((0, 0.0), |(f, s), x| (f + x.frames, s + f64::from(x.seconds)));
        if seconds > 0.0 { f64::from(frames) / seconds } else { 0.0 }
    }

    /// `None` where bytes are not counted.
    pub fn mbps(&self) -> Option<f64> {
        let mut seconds = 0.0;
        let mut bytes = 0;
        for sample in self.recent() {
            bytes += sample.bytes?;
            seconds += f64::from(sample.seconds);
        }
        (seconds > 0.0).then(|| bytes as f64 * 8.0 / 1e6 / seconds)
    }

    /// The rows of text, each with its colour, in two columns.
    fn rows(&self) -> Vec<[(String, [u8; 4]); 2]> {
        let last = self.samples.back().copied().unwrap_or_default();
        let none = || (String::new(), TEXT_COLOR);
        let rate = |v: f32, warn: f32, bad: f32| if v >= bad { BAD } else if v >= warn { WARN } else { GOOD };
        let rtt = match last.rtt_ms {
            Some(ms) => (format!("RTT {ms:.1}ms +/-{:.1}ms", last.rtt_spread_ms), rate(ms, 50.0, 100.0)),
            None => ("RTT --".into(), DIM),
        };
        let loss = last.loss();
        let fec = if last.failed > 0 { BAD } else if last.recovered > 0 { WARN } else { GOOD };
        let decode = match last.decode_ms {
            Some(ms) => (format!("DEC {ms:.1}ms"), rate(ms, 16.0, 33.0)),
            None => ("DEC --".into(), DIM),
        };
        let what = [self.streamer.as_str(), self.codec].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>();
        let mut stream = if what.is_empty() { "--".to_owned() } else { what.join("  ") };
        if self.size.0 > 0 {
            stream += &format!("  {}x{}", self.size.0, self.size.1);
        }
        if let Some(mbps) = self.mbps().filter(|m| *m > 0.0) {
            stream += &format!("  {mbps:.1}Mbps");
        }
        let named = |name: &str| if name.is_empty() { "--".to_owned() } else { name.to_owned() };
        vec![
            [rtt, (format!("LOSS {loss:.1}%"), if loss >= 2.0 { BAD } else if loss > 0.0 { WARN } else { GOOD })],
            [(format!("JIT {:.1}ms", last.jitter_ms), rate(last.jitter_ms, 8.0, 20.0)), (format!("BUF {:.1}ms", last.buffer_ms), TEXT_COLOR)],
            [(format!("FEC recv/rec/fail {}/{}/{}", last.correction, last.recovered, last.failed), fec), none()],
            [(format!("FPS {:.1}", self.fps()), TEXT_COLOR), decode],
            [(format!("HOST {:.1}ms", last.host_ms), rate(last.host_ms, 10.0, 20.0)), none()],
            [(stream, TEXT_COLOR), none()],
            [(format!("ENCODE {}", named(&self.encoder)), TEXT_COLOR), none()],
            [(format!("DECODE {}", named(&self.decoder)), TEXT_COLOR), none()],
        ]
    }
}

/// Straight RGBA, `over` on top of what is there.
fn blend(pixel: &mut [u8], [r, g, b, a]: [u8; 4], share: f32) {
    let share = share * f32::from(a) / 255.0;
    let under = f32::from(pixel[3]) / 255.0;
    let whole = share + under * (1.0 - share);
    if whole <= 0.0 {
        return;
    }
    for (channel, ink) in pixel.iter_mut().zip([r, g, b]) {
        *channel = ((f32::from(ink) * share + f32::from(*channel) * under * (1.0 - share)) / whole).round() as u8;
    }
    pixel[3] = (whole * 255.0).round() as u8;
}

fn lighten([r, g, b, a]: [u8; 4], amount: f32) -> [u8; 4] {
    let up = |c: u8| (f32::from(c) + (255.0 - f32::from(c)) * amount) as u8;
    [up(r), up(g), up(b), a]
}

struct Canvas {
    pixels: Vec<u8>,
}

impl Canvas {
    const WIDTH: usize = NOTE_SIZE.0 as usize;
    const HEIGHT: usize = NOTE_SIZE.1 as usize;

    fn put(&mut self, x: i32, y: i32, color: [u8; 4], share: f32) {
        if (0..Self::WIDTH as i32).contains(&x) && (0..Self::HEIGHT as i32).contains(&y) {
            blend(&mut self.pixels[(y as usize * Self::WIDTH + x as usize) * 4..][..4], color, share);
        }
    }

    /// With a dark halo, so it reads over any picture, and lighter at the top
    /// of each letter.
    fn text(&mut self, font: &FontRef, x: f32, baseline: f32, text: &str, color: [u8; 4]) {
        let scale = PxScale::from(TEXT);
        let scaled = font.as_scaled(scale);
        let tall = scaled.ascent() - scaled.descent();
        let shapes: Vec<_> = {
            let mut x = x;
            text.chars()
                .filter_map(|c| {
                    let id = scaled.glyph_id(c);
                    let shape = font.outline_glyph(id.with_scale_and_position(scale, point(x, baseline)));
                    x += scaled.h_advance(id);
                    shape
                })
                .collect()
        };
        let top = lighten(color, 0.55);
        for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            for shape in &shapes {
                let corner = shape.px_bounds().min;
                shape.draw(|gx, gy, share| self.put(corner.x as i32 + gx as i32 + dx, corner.y as i32 + gy as i32 + dy, OUTLINE, share.min(1.0)));
            }
        }
        for shape in &shapes {
            let corner = shape.px_bounds().min;
            // From the top of the line, so every letter fades alike.
            let line_top = baseline - scaled.ascent();
            shape.draw(|gx, gy, share| {
                let y = corner.y + gy as f32;
                let t = ((y - line_top) / tall).clamp(0.0, 1.0);
                let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
                let ink = [mix(top[0], color[0]), mix(top[1], color[1]), mix(top[2], color[2]), 255];
                self.put(corner.x as i32 + gx as i32, y as i32, ink, share.min(1.0));
            });
        }
    }

    /// Each sample a dot at its own height, coloured by that height: packets
    /// arrive unevenly, and dots show it where a line would smooth it over.
    fn dots(&mut self, area: (usize, usize, usize, usize), samples: &VecDeque<Sample>, value: impl Fn(&Sample) -> Option<f32>, most: f32) {
        let (x0, y0, width, height) = area;
        for (column, sample) in columns(x0, width, samples) {
            let Some(v) = value(sample) else { continue };
            let share = (v / most).clamp(0.0, 1.0);
            let color = if share >= 0.66 { BAD } else if share >= 0.33 { WARN } else { GOOD };
            let y = (y0 + height - 1) as i32 - (share * (height - 1) as f32) as i32;
            for dy in 0..4 {
                if y - dy >= y0 as i32 {
                    self.put(column, y - dy, color, 1.0);
                }
            }
        }
    }

    /// Recovered packets in yellow, lost ones in red above them; even one is
    /// never too small to see.
    fn events(&mut self, (x0, y0, width, height): (usize, usize, usize, usize), samples: &VecDeque<Sample>) {
        const LEAST: i32 = 6;
        let (top, bottom) = (y0 as i32, (y0 + height - 1) as i32);
        for (column, sample) in columns(x0, width, samples) {
            if sample.recovered == 0 && sample.failed == 0 {
                self.put(column, bottom, DIM, 1.0);
                continue;
            }
            let mut y = bottom;
            for (count, weight, color) in [(sample.recovered, 1, WARN), (sample.failed, 2, BAD)] {
                if count == 0 {
                    continue;
                }
                let bar = (LEAST + count.min(1000) as i32 * weight).min(y - top + 1);
                for dy in 0..bar {
                    self.put(column, y - dy, color, 1.0);
                }
                y -= bar;
            }
        }
    }
}

/// The newest sample at the right edge.
fn columns(x0: usize, width: usize, samples: &VecDeque<Sample>) -> impl Iterator<Item = (i32, &Sample)> {
    let n = samples.len().min(width);
    samples.iter().skip(samples.len() - n).enumerate().map(move |(i, s)| ((x0 + width - n + i) as i32, s))
}

/// Straight RGBA of `NOTE_SIZE`. `background` is in percent.
pub fn draw(graph: &Graph, background: u32) -> Vec<u8> {
    static PARSED: OnceLock<FontRef> = OnceLock::new();
    let font = PARSED.get_or_init(|| FontRef::try_from_slice(FONT).expect("the app's own font"));
    let (width, height) = (Canvas::WIDTH, Canvas::HEIGHT);
    let wash = (WASH * background.min(100) as f32 / 100.0 * 255.0) as u8;
    let mut canvas = Canvas { pixels: [0, 0, 0, wash].repeat(width * height) };

    let scaled = font.as_scaled(PxScale::from(TEXT));
    let line = (scaled.height() + scaled.line_gap()).ceil();
    let measure = |text: &str| text.chars().map(|c| scaled.h_advance(scaled.glyph_id(c))).sum::<f32>();
    // As wide as the widest it shows, so it does not move with the numbers.
    let right = ["LOSS 100.0%", "BUF 999.9ms", "DEC 999.9ms"].map(measure).into_iter().fold(0.0, f32::max);
    let second = width as f32 - MARGIN - right;
    let mut baseline = MARGIN + scaled.ascent();
    for [left, right] in graph.rows() {
        canvas.text(font, MARGIN, baseline, &left.0, left.1);
        if !right.0.is_empty() {
            canvas.text(font, second, baseline, &right.0, right.1);
        }
        baseline += line;
    }

    let top = (baseline - scaled.ascent() + 4.0) as usize;
    let margin = MARGIN as usize;
    let each = (height.saturating_sub(top + margin + 2 * GAP) / 3).max(20);
    let area = |i: usize| (margin, top + i * (each + GAP), HISTORY, each);
    canvas.dots(area(0), &graph.samples, |s| s.rtt_ms, 100.0);
    canvas.events(area(1), &graph.samples);
    canvas.dots(area(2), &graph.samples, |s| s.decode_ms.filter(|ms| *ms > 0.0), 66.0);
    canvas.pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(rtt: f32) -> Sample {
        Sample { rtt_ms: Some(rtt), video: 90, correction: 10, frames: 6, seconds: 0.1, decode_ms: Some(4.0), bytes: Some(250_000), ..Default::default() }
    }

    #[test]
    fn averages_over_the_last_second() {
        let mut graph = Graph::default();
        for i in 0..30 {
            graph.push(sample(i as f32));
        }
        assert!((graph.fps() - 60.0).abs() < 1e-6);
        assert!((graph.mbps().unwrap() - 20.0).abs() < 1e-6);
        graph.push(Sample { bytes: None, ..sample(1.0) });
        assert_eq!(graph.mbps(), None, "not counted");
        for _ in 0..HISTORY {
            graph.push(sample(1.0));
        }
        assert_eq!(graph.samples.len(), HISTORY);
    }

    #[test]
    fn recovered_packets_are_loss_too() {
        assert_eq!(Sample { video: 95, correction: 5, recovered: 1, failed: 1, ..Default::default() }.loss(), 2.0);
        assert_eq!(Sample::default().loss(), 0.0);
    }

    #[test]
    fn draws_text_graphs_and_the_wash() {
        let at = |pixels: &[u8], x: usize, y: usize| pixels[(y * Canvas::WIDTH + x) * 4..][..4].to_vec();
        let mut graph = Graph { streamer: "USBridge Streamer".into(), codec: "H.265", size: (1920, 1080), decoder: "Apple M2".into(), ..Default::default() };
        for i in 0..HISTORY {
            graph.push(Sample { recovered: u32::from(i % 50 == 0), ..sample((i % 120) as f32) });
        }
        let full = draw(&graph, 100);
        assert_eq!(full.len(), Canvas::WIDTH * Canvas::HEIGHT * 4);
        assert!(full.chunks(4).any(|p| p[..3] == GOOD[..3]), "green dots");
        assert!(full.chunks(4).any(|p| p[..3] == BAD[..3]), "high ones red");
        assert!(full.chunks(4).any(|p| p[..3] == WARN[..3]), "recovered packets");
        assert_eq!(at(&full, 1, Canvas::HEIGHT - 1), [0, 0, 0, (WASH * 255.0) as u8]);
        let clear = draw(&graph, 0);
        assert_eq!(at(&clear, 1, Canvas::HEIGHT - 1), [0; 4]);
        if let Ok(path) = std::env::var("NET_GRAPH_PNG") {
            let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
            let mut png = png::Encoder::new(file, NOTE_SIZE.0, NOTE_SIZE.1);
            png.set_color(png::ColorType::Rgba);
            png.write_header().unwrap().write_image_data(&full).unwrap();
        }
        // Names longer than there is room for are cut off.
        draw(&Graph { encoder: "x".repeat(200), ..graph }, 50);
    }
}
