//! Finds buttons and text on a picture of a screen, as the KVM does on its own
//! chip: an icon detector, a text detector and a reader of single lines.
//!
//! What it finds has the form of the KVM's `ui.parse`, so an assistant sees no
//! difference.

mod area;
mod decode;
mod draw;
mod files;
mod model;
mod picture;

use std::sync::Mutex;

use serde::Serialize;

pub use area::Area;
pub use draw::{marked, overlay};
pub use files::{Files, MODELS_BYTES, download, missing};
pub use picture::Picture;

use area::{crowded, largest_of, tiles};
use decode::{ANCHORS, ICON_SIZE, LETTERS, LINE_HEIGHT, LINE_WIDTH, STEPS, TEXT_SIZE};
use model::Model;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the picture cannot be read: {0}")]
    Picture(String),
    #[error("{}", if cfg!(target_os = "android") { "Not available on Android yet." } else { "Not available: ONNX Runtime is missing from this installation." })]
    NoRuntime,
    #[error("ONNX Runtime does not start: {0}")]
    Runtime(String),
    #[error("{0} does not work: {1}")]
    Model(String, String),
    #[error("{0}")]
    Download(String),
}

/// Something to click.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Icon {
    pub id: String,
    pub bbox: Area,
    pub confidence: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Text {
    pub id: String,
    pub bbox: Area,
    pub text: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Screen {
    #[serde(rename = "ui_elements")]
    pub icons: Vec<Icon>,
    pub text: Vec<Text>,
    pub image_width: usize,
    pub image_height: usize,
    #[serde(rename = "_backend")]
    pub backend: String,
    /// Where a closer look may tell more.
    #[serde(rename = "zoom_hints", skip_serializing_if = "Vec::is_empty")]
    pub crowded: Vec<Area>,
}

/// The loaded models. Icons and text can be looked for at the same time.
pub struct Finder {
    icons: Mutex<Model>,
    lines: Mutex<Model>,
    reader: Mutex<Model>,
    letters: Vec<&'static str>,
    backend: String,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Hex numbers over both, as an assistant names them.
fn number(icons: &mut [Icon], text: &mut [Text]) {
    let ids = icons.iter_mut().map(|i| &mut i.id).chain(text.iter_mut().map(|t| &mut t.id));
    ids.enumerate().for_each(|(n, id)| *id = format!("{n:02X}"));
}

/// Gives every icon the text in it, or else the lines right below.
fn label(icons: &mut [Icon], text: &[Text]) {
    const GAP: f64 = 45.0;
    const ASIDE: f64 = 70.0;
    const MOST: usize = 3;
    let mut taken = vec![false; text.len()];
    let mut inside: Vec<_> = (0..icons.len()).flat_map(|i| (0..text.len()).map(move |t| (i, t))).filter(|(i, t)| icons[*i].bbox.touches(&text[*t].bbox)).collect();
    inside.sort_by(|a, b| icons[a.0].bbox.aside(&text[a.1].bbox).total_cmp(&icons[b.0].bbox.aside(&text[b.1].bbox)));
    for (i, t) in inside {
        if !taken[t] && icons[i].label.is_empty() {
            taken[t] = true;
            icons[i].label.clone_from(&text[t].text);
        }
    }
    for icon in icons.iter_mut().filter(|i| i.label.is_empty()) {
        let (mut bottom, mut lines) = (icon.bbox.y2, Vec::new());
        while lines.len() < MOST {
            let gap = |t: &usize| text[*t].bbox.y1 - bottom;
            let below = (0..text.len()).filter(|t| !taken[*t] && (0.0..=GAP).contains(&gap(t)) && icon.bbox.aside(&text[*t].bbox) <= ASIDE);
            let Some(next) = below.min_by(|a, b| gap(a).total_cmp(&gap(b))) else { break };
            taken[next] = true;
            bottom = text[next].bbox.y2;
            lines.push(text[next].text.as_str());
        }
        icon.label = lines.join(" ");
    }
}

impl Finder {
    /// Takes seconds.
    pub fn load(files: &Files) -> Result<Self, Error> {
        let size = |side: usize| side as i64;
        let icons = Model::load(files, "icon_detect.onnx", vec![3, size(ICON_SIZE), size(ICON_SIZE)], 5 * ANCHORS, true)?;
        let lines = Model::load(files, "dbnet.onnx", vec![3, size(TEXT_SIZE), size(TEXT_SIZE)], TEXT_SIZE * TEXT_SIZE, true)?;
        // Core ML is five times slower than the processor at this one.
        let reader = Model::load(files, "svtr.onnx", vec![3, size(LINE_HEIGHT), size(LINE_WIDTH)], STEPS * LETTERS, !cfg!(target_os = "macos"))?;
        let backend = format!("local-onnx-{}", icons.runs_on());
        tracing::info!(target: "vision", backend, "the models are ready");
        Ok(Self { icons: icons.into(), lines: lines.into(), reader: reader.into(), letters: include_str!("letters.txt").lines().collect(), backend })
    }

    /// Without their labels, in a fraction of a second.
    pub fn icons(&self, picture: &Picture) -> Result<Vec<Icon>, Error> {
        if picture.is_empty() {
            return Ok(Vec::new());
        }
        let (square, place) = picture.clearer(true).boxed(ICON_SIZE);
        let mut input = Vec::new();
        square.planes(&mut input);
        let mut found = decode::icons(&lock(&self.icons).run(input, 1)?);
        found.iter_mut().for_each(|i| i.bbox = place.original(&i.bbox));
        number(&mut found, &mut []);
        Ok(found)
    }

    fn lines(&self, picture: &Picture) -> Result<Vec<Area>, Error> {
        const SHARED: usize = 150;
        let mut found = Vec::new();
        for tile in tiles(picture.width, picture.height, TEXT_SIZE, SHARED) {
            let (square, place) = picture.crop(&tile).boxed(TEXT_SIZE);
            let mut input = Vec::new();
            square.clearer(false).planes(&mut input);
            let likely = lock(&self.lines).run(input, 1)?;
            found.extend(decode::lines(&likely).iter().map(|line| {
                let a = place.original(line);
                Area { x1: a.x1 + tile.x1, y1: a.y1 + tile.y1, x2: a.x2 + tile.x1, y2: a.y2 + tile.y1 }
            }));
        }
        Ok(largest_of(found))
    }

    fn read(&self, picture: &Picture, lines: &[Area]) -> Result<Vec<Text>, Error> {
        /// More at a time gain little.
        const TOGETHER: usize = 32;
        let parts: Vec<_> = lines
            .iter()
            .enumerate()
            .flat_map(|(line, area)| decode::parts(area).into_iter().map(move |part| (line, picture.crop(&part))))
            .filter(|(_, part)| part.width >= 2 && part.height >= 2)
            .collect();
        let mut read: Vec<Vec<(String, f64)>> = vec![Vec::new(); lines.len()];
        for together in parts.chunks(TOGETHER) {
            let mut input = Vec::with_capacity(together.len() * 3 * LINE_HEIGHT * LINE_WIDTH);
            together.iter().for_each(|(_, part)| line_input(part).planes(&mut input));
            let output = lock(&self.reader).run(input, together.len())?;
            for ((line, _), raw) in together.iter().zip(output.chunks_exact(STEPS * LETTERS)) {
                let (text, sure) = decode::text(raw, &self.letters);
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

    /// Text takes seconds more.
    pub fn screen(&self, picture: &Picture, with_text: bool) -> Result<Screen, Error> {
        let mut icons = self.icons(picture)?;
        let mut text = if with_text { self.read(picture, &self.lines(picture)?)? } else { Vec::new() };
        label(&mut icons, &text);
        number(&mut icons, &mut text);
        let crowded = if with_text { crowded(icons.iter().map(|i| i.bbox)) } else { Vec::new() };
        Ok(Screen { icons, text, image_width: picture.width, image_height: picture.height, backend: self.backend.clone(), crowded })
    }

    /// Only what may name an icon, for a look at a moving picture. `placed` gets
    /// the lines as soon as they are found, which is long before they are read.
    pub fn text_near_icons(&self, picture: &Picture, placed: impl FnOnce(Vec<Text>)) -> Result<Vec<Text>, Error> {
        const NEAR: f64 = 80.0;
        let mut icons = self.icons(picture)?;
        let mut lines = self.lines(picture)?;
        lines.retain(|line| icons.is_empty() || icons.iter().any(|i| i.bbox.grown(NEAR).touches(line)));
        placed(lines.iter().map(|bbox| Text { bbox: *bbox, ..Text::default() }).collect());
        let mut text = self.read(picture, &lines)?;
        number(&mut icons, &mut text);
        Ok(text)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str, x1: f64, y1: f64, x2: f64, y2: f64) -> Text {
        Text { text: text.into(), bbox: Area { x1, y1, x2, y2 }, ..Text::default() }
    }

    #[test]
    fn icons_are_named_by_the_text_in_or_under_them() {
        let icon = |x1: f64, y1: f64, x2: f64, y2: f64| Icon { bbox: Area { x1, y1, x2, y2 }, ..Icon::default() };
        let mut icons = [icon(0.0, 0.0, 100.0, 30.0), icon(300.0, 0.0, 340.0, 40.0), icon(600.0, 0.0, 640.0, 40.0)];
        let lines = [text("Save", 20.0, 5.0, 60.0, 25.0), text("Recycle", 295.0, 45.0, 345.0, 55.0), text("Bin", 310.0, 58.0, 330.0, 68.0), text("Far", 600.0, 200.0, 640.0, 210.0)];
        label(&mut icons, &lines);
        assert_eq!(icons.each_ref().map(|i| i.label.as_str()), ["Save", "Recycle Bin", ""]);
    }

    #[test]
    fn it_has_the_form_of_the_kvm() {
        let (mut icons, mut lines) = ([Icon::default(), Icon::default()], [text("Save", 0.0, 0.0, 1.0, 1.0)]);
        number(&mut icons, &mut lines);
        let screen = Screen { icons: icons.into(), text: lines.into(), image_width: 2, ..Screen::default() };
        let json = serde_json::to_value(&screen).unwrap();
        assert!(json["ui_elements"][1]["id"] == "01" && json["text"][0]["id"] == "02" && json["text"][0]["text"] == "Save", "{json}");
        assert!(json["ui_elements"][0].get("label").is_none() && json.get("zoom_hints").is_none() && json["image_width"] == 2);
    }
}
