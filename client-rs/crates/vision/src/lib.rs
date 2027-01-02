//! Finds buttons and text on a picture of a screen, as the KVM does on its own
//! chip: an icon detector, and a reader of text that depends on the system.
//!
//! What it finds has the form of the KVM's `ui.parse`, so an assistant sees no
//! difference.

mod area;
mod decode;
mod draw;
mod files;
mod glance;
mod model;
mod outline;
mod picture;
mod text;
mod watch;

use std::sync::Mutex;

use serde::Serialize;

pub use area::Area;
pub use draw::{marked, overlay};
pub use files::{Files, download, missing};
pub use glance::Glance;
pub use outline::Element;
pub use picture::Picture;
pub use watch::Watch;

use area::crowded;
use decode::{ANCHORS, ICON_SIZE};
use model::Model;
use text::Reader;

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
    #[error("the text cannot be read: {0}")]
    Text(String),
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
    reader: Box<dyn Reader>,
    backend: String,
    /// What was last found for whoever asks for a whole screen.
    seen: Mutex<(Watch<Icon>, Watch<Text>)>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Hex numbers over both, as an assistant names them.
pub fn number(icons: &mut [Icon], text: &mut [Text]) {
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
        let mut icons = Model::load(files, "icon_detect.onnx", true)?;
        icons.prepare(1, ICON_SIZE, ICON_SIZE, 5 * ANCHORS)?;
        let backend = format!("local-onnx-{}", icons.runs_on());
        tracing::info!(target: "vision", backend, "the models are ready");
        Ok(Self { icons: icons.into(), reader: text::reader(files)?, backend, seen: Mutex::default() })
    }

    /// Without their labels, in a fraction of a second.
    pub fn icons(&self, picture: &Picture) -> Result<Vec<Icon>, Error> {
        if picture.is_empty() {
            return Ok(Vec::new());
        }
        let (square, place) = picture.boxed_clearer(ICON_SIZE);
        let mut input = Vec::new();
        square.planes(&mut input);
        let mut found = decode::icons(&lock(&self.icons).run(input, ICON_SIZE, ICON_SIZE, 5 * ANCHORS)?);
        found.iter_mut().for_each(|i| i.bbox = place.original(&i.bbox));
        number(&mut found, &mut []);
        Ok(found)
    }

    /// Text takes longer than icons. Only what changed since the last time is
    /// looked at again.
    pub fn screen(&self, picture: &Picture, with_text: bool) -> Result<Screen, Error> {
        let mut seen = lock(&self.seen);
        let (icons, lines) = &mut *seen;
        let mut read = || if with_text { lines.text(self, picture, |_| ()).map(|_| lines.found().to_vec()) } else { Ok(Vec::new()) };
        // Somebody waits, so both at once.
        let (icons, text) = std::thread::scope(|scope| {
            let icons = scope.spawn(|| icons.icons(self, picture).map(|_| icons.found().to_vec()));
            let text = read();
            (icons.join().unwrap_or_else(|_| Err(Error::Runtime("the icon detector crashed".into()))), text)
        });
        let (mut icons, mut text) = (icons?, text?);
        label(&mut icons, &text);
        number(&mut icons, &mut text);
        let crowded = if with_text { crowded(icons.iter().map(|i| i.bbox)) } else { Vec::new() };
        Ok(Screen { icons, text, image_width: picture.width, image_height: picture.height, backend: self.backend.clone(), crowded })
    }

    /// For a look at a moving picture: all of it, or only what may name an icon
    /// where reading takes long. `placed` gets the lines before they are read,
    /// where that takes long. They have no numbers yet.
    pub fn text(&self, picture: &Picture, mut placed: impl FnMut(Vec<Text>)) -> Result<Vec<Text>, Error> {
        const NEAR: f64 = 80.0;
        let icons = if self.reader.is_quick() { Vec::new() } else { self.icons(picture)? };
        let wanted = |line: &Area| icons.is_empty() || icons.iter().any(|i| i.bbox.grown(NEAR).touches(line));
        self.reader.read(picture, &wanted, &mut placed)
    }

    /// Whether a whole screen of text takes less than a second.
    pub fn reads_quickly(&self) -> bool {
        self.reader.is_quick()
    }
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
