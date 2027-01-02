//! Game controls over the picture: layouts of sticks and buttons that turn
//! touches into keys, the mouse and a gamepad. Files and share codes are
//! those of the Go client (`client/internal/gui/touchctl`).

mod engine;
pub mod keys;

use std::collections::BTreeMap;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

pub use engine::{Act, Engine, Mark, Pad, Phase};

pub const FILE: &str = "game_controls.json";
const SHARE_PREFIX: &str = "USBRIDGE-PAD1:";
/// Inputs one button presses together.
pub const MOST_KEYS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Four keys.
    Joystick,
    /// A key, several together, or a mouse button.
    Button,
    /// An area where dragging moves the mouse.
    Lookpad,
    PadStick,
    PadButton,
    /// Opens the menu of the controls.
    Menu,
    /// Of a newer version.
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Pressed the whole time a finger is down.
    #[default]
    Hold,
    /// Pressed and let go at once.
    Tap,
    /// Stays pressed until the next tap.
    Toggle,
    /// Pressed again and again.
    Turbo,
    #[serde(other)]
    Other,
}

/// What a finger does beside the controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FreeMode {
    #[serde(rename = "none")]
    Nothing,
    /// A tap clicks, holding still clicks right, moving drags.
    #[default]
    #[serde(rename = "pointer")]
    Pointer,
    /// A tap clicks, moving turns the camera with the right button held.
    #[serde(rename = "pointer_rmbdrag")]
    Camera,
    /// Moving moves the mouse, a tap clicks.
    #[serde(rename = "mouselook")]
    Look,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Free {
    pub mode: FreeMode,
    /// How far the mouse goes for every logical pixel of a finger.
    pub sens: f32,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Places are the centre, as a share of the area; sizes are logical pixels,
/// so that buttons fit a finger on any screen.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    /// Of an area.
    #[serde(skip_serializing_if = "is_default")]
    pub w: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub h: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub label: String,

    /// Pressed together, in this order.
    #[serde(skip_serializing_if = "is_default")]
    pub bind: Vec<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub mode: Mode,
    #[serde(skip_serializing_if = "is_default")]
    pub rate_ms: u32,
    /// Tapped twice, it stays pressed.
    #[serde(skip_serializing_if = "is_default")]
    pub lock2tap: bool,
    /// Dragging the held button moves the mouse too.
    #[serde(skip_serializing_if = "is_default")]
    pub look: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub sens: f32,
    /// Held while an area is dragged.
    #[serde(skip_serializing_if = "is_default")]
    pub hold_bind: String,

    /// Up, left, down, right.
    #[serde(skip_serializing_if = "is_default")]
    pub keys: Vec<String>,
    /// Two keys between the directions.
    #[serde(skip_serializing_if = "is_default")]
    pub diag: bool,
    /// The middle is where the finger comes down.
    #[serde(skip_serializing_if = "is_default")]
    pub floating: bool,
    /// Shares of the radius: nothing happens below the first, and past the
    /// second `outer` is held as well.
    #[serde(skip_serializing_if = "is_default")]
    pub dead: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub outer: String,
    #[serde(skip_serializing_if = "is_default")]
    pub outer_at: f32,

    /// "L" or "R".
    #[serde(skip_serializing_if = "is_default")]
    pub stick: String,
    #[serde(skip_serializing_if = "is_default")]
    pub pad: String,
}

/// The buttons of a gamepad, by their flags in Limelight.h. The triggers
/// are no buttons there.
pub const PAD_BUTTONS: [(&str, u32); 17] = [
    ("A", 0x1000), ("B", 0x2000), ("X", 0x4000), ("Y", 0x8000), ("LB", 0x0100), ("RB", 0x0200), ("LT", 0), ("RT", 0), ("LS", 0x0040), ("RS", 0x0080),
    ("UP", 0x0001), ("DOWN", 0x0002), ("LEFT", 0x0004), ("RIGHT", 0x0008), ("BACK", 0x0020), ("START", 0x0010), ("GUIDE", 0x0400),
];

/// What a control looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    Round,
    Pill,
    Square,
    Stick,
    Area,
}

const WASD: [&str; 4] = ["W", "A", "S", "D"];

impl Control {
    pub fn new(kind: Kind) -> Self {
        let mut control = Self { kind, x: 0.5, y: 0.5, size: Self::usual_size(kind), ..Self::default() };
        match kind {
            Kind::Button => control.bind = vec!["SPACE".into()],
            Kind::Joystick => control.diag = true,
            Kind::PadButton => control.pad = "A".into(),
            _ => {}
        }
        control
    }

    fn usual_size(kind: Kind) -> f32 {
        match kind {
            Kind::Joystick | Kind::PadStick => 130.0,
            Kind::Lookpad => 200.0,
            Kind::Menu => 36.0,
            Kind::PadButton => 48.0,
            Kind::Button | Kind::Unknown => 56.0,
        }
    }

    pub fn shape(&self) -> Shape {
        match (self.kind, self.pad.as_str()) {
            (Kind::Joystick | Kind::PadStick, _) => Shape::Stick,
            (Kind::Lookpad, _) => Shape::Area,
            (Kind::PadButton, "BACK" | "START" | "GUIDE") => Shape::Pill,
            (Kind::PadButton, "UP" | "DOWN" | "LEFT" | "RIGHT") => Shape::Square,
            _ => Shape::Round,
        }
    }

    /// Width and height.
    pub fn extent(&self) -> (f32, f32) {
        match self.shape() {
            Shape::Area => (self.w, self.h),
            Shape::Pill => (self.size * 1.6, self.size * 0.7),
            _ => (self.size, self.size),
        }
    }

    /// Its middle in an area of this size, where all of it is inside.
    pub fn middle(&self, area: (f32, f32)) -> (f32, f32) {
        let (width, height) = self.extent();
        let inside = |share: f32, size: f32, all: f32| if size >= all { all / 2.0 } else { (share * all).clamp(size / 2.0, all - size / 2.0) };
        (inside(self.x, width, area.0), inside(self.y, height, area.1))
    }

    /// In percent of what is usual for its kind.
    pub fn percent(&self) -> f32 {
        let size = if self.kind == Kind::Lookpad { self.w } else { self.size };
        size / Self::usual_size(self.kind) * 100.0
    }

    pub fn resize(&mut self, percent: f32) {
        let size = Self::usual_size(self.kind) * percent / 100.0;
        if self.kind == Kind::Lookpad {
            self.h *= size / self.w.max(1.0);
            self.w = size;
        } else {
            self.size = size;
        }
    }

    pub fn text(&self) -> String {
        if !self.label.is_empty() {
            return self.label.clone();
        }
        match (self.kind, self.pad.as_str()) {
            (Kind::Button, _) => self.bind.join("+"),
            (Kind::PadStick, _) => format!("{}S", self.stick),
            (Kind::PadButton, "UP") => "▲".into(),
            (Kind::PadButton, "DOWN") => "▼".into(),
            (Kind::PadButton, "LEFT") => "◀".into(),
            (Kind::PadButton, "RIGHT") => "▶".into(),
            (Kind::PadButton, pad) => pad.into(),
            _ => String::new(),
        }
    }

    /// Fills in what is missing. Returns whether it can work.
    fn mend(&mut self) -> bool {
        let part = |v: f32| v > 0.0 && v < 1.0;
        let some = |v: f32| v > 0.0;
        (self.x, self.y) = (share(self.x), share(self.y));
        or(&mut self.size, some, 64.0);
        if self.look || self.kind == Kind::Lookpad {
            or(&mut self.sens, some, USUAL_SENS);
        }
        match self.kind {
            Kind::Button => {
                self.bind.truncate(MOST_KEYS);
                if self.mode == Mode::Other {
                    self.mode = Mode::Hold;
                }
                if self.rate_ms == 0 {
                    self.rate_ms = 100;
                }
                self.bind.iter().any(|name| keys::parse(name).is_some())
            }
            Kind::Joystick => {
                if self.keys.len() != 4 {
                    self.keys = WASD.map(Into::into).into();
                }
                or(&mut self.dead, part, 0.25);
                or(&mut self.outer_at, |v| v > 0.0 && v <= 1.0, 0.9);
                true
            }
            Kind::Lookpad => {
                or(&mut self.w, some, 200.0);
                or(&mut self.h, some, 150.0);
                true
            }
            Kind::PadStick => {
                if self.stick != "R" {
                    self.stick = "L".into();
                }
                or(&mut self.dead, part, 0.1);
                true
            }
            Kind::PadButton => {
                self.pad.make_ascii_uppercase();
                PAD_BUTTONS.iter().any(|(name, _)| *name == self.pad)
            }
            Kind::Menu => true,
            Kind::Unknown => false,
        }
    }
}

const USUAL_SENS: f32 = 1.5;

/// Takes the usual value where this one makes no sense.
fn or(value: &mut f32, fits: impl Fn(f32) -> bool, usual: f32) {
    if !fits(*value) {
        *value = usual;
    }
}

/// NaN is none.
fn share(value: f32) -> f32 {
    if value > 0.0 { value.min(1.0) } else { 0.0 }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "is_default")]
    pub game: String,
    pub opacity: f32,
    /// Between the inputs that one button presses together.
    #[serde(skip_serializing_if = "is_default")]
    pub gap_ms: u32,
    /// Controls look the same while they are pressed.
    #[serde(skip_serializing_if = "is_default")]
    pub quiet: bool,
    pub free: Free,
    pub controls: Vec<Control>,
}

#[derive(Debug, thiserror::Error)]
pub enum CodeError {
    #[error("This is no code of a layout.")]
    Unreadable,
    #[error("The layout has no controls.")]
    Empty,
}

impl Layout {
    /// Fills in what is missing and drops what cannot work.
    pub fn mend(&mut self) {
        if !(self.opacity > 0.0 && self.opacity <= 1.0) {
            self.opacity = 0.6;
        }
        if self.gap_ms == 0 {
            self.gap_ms = 30;
        }
        if self.free.mode == FreeMode::Other {
            self.free.mode = FreeMode::Pointer;
        }
        or(&mut self.free.sens, |v| v > 0.0, USUAL_SENS);
        self.controls.retain_mut(Control::mend);
        for i in 0..self.controls.len() {
            let (before, rest) = self.controls.split_at_mut(i);
            if rest[0].id.is_empty() || before.iter().any(|c| c.id == rest[0].id) {
                rest[0].id = (0..).map(|n| format!("c{n}")).find(|id| before.iter().chain(&rest[1..]).all(|c| c.id != *id)).unwrap_or_default();
            }
        }
        // Without its button there is no way back.
        if !self.controls.is_empty() && !self.controls.iter().any(|c| c.kind == Kind::Menu) {
            self.controls.push(Control { id: "menu".into(), x: 0.04, y: 0.077, ..Control::new(Kind::Menu) });
        }
    }

    /// Only the way to the menu; the picture takes touches as usual.
    pub fn folded(&self) -> Self {
        let controls = self.controls.iter().filter(|c| c.kind == Kind::Menu).cloned().collect();
        Self { controls, free: Free { mode: FreeMode::Pointer, sens: USUAL_SENS }, ..self.clone() }
    }

    pub fn uses_pad(&self) -> bool {
        self.controls.iter().any(|c| matches!(c.kind, Kind::PadStick | Kind::PadButton))
    }

    pub fn is_preset(&self) -> bool {
        self.id.starts_with("preset-")
    }

    /// One line to send to somebody.
    pub fn code(&self) -> String {
        let shared = Self { id: String::new(), ..self.clone() };
        let json = serde_json::to_vec(&shared).unwrap_or_default();
        format!("{SHARE_PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }

    /// The layout of a code, or of the JSON it is made of.
    pub fn from_code(code: &str) -> Result<Self, CodeError> {
        let code = code.trim();
        let json = match code.strip_prefix(SHARE_PREFIX) {
            Some(packed) => URL_SAFE_NO_PAD.decode(packed).map_err(|_| CodeError::Unreadable)?,
            None => code.as_bytes().to_vec(),
        };
        let mut layout: Self = serde_json::from_slice(&json).map_err(|_| CodeError::Unreadable)?;
        layout.id.clear();
        layout.mend();
        if layout.controls.is_empty() {
            return Err(CodeError::Empty);
        }
        if layout.name.trim().is_empty() {
            layout.name = "Layout".into();
        }
        Ok(layout)
    }
}

/// The layouts everybody has, by name.
pub fn presets() -> Vec<Layout> {
    [
        include_str!("presets/gta5_kbm.json"), include_str!("presets/gta5_pad.json"), include_str!("presets/silksong_kbd.json"), include_str!("presets/silksong_pad.json"),
        include_str!("presets/metin2.json"), include_str!("presets/wasd.json"),
    ].iter().filter_map(|json| {
        let mut layout: Layout = serde_json::from_str(json).ok()?;
        layout.mend();
        Some(layout)
    }).collect()
}

/// An entry of the menu: a game with its variants, or a layout of the user.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub variants: Vec<Layout>,
}

/// What is saved: the user's layouts, and the one each machine uses.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub layouts: Vec<Layout>,
    pub active: BTreeMap<String, String>,
}

impl Library {
    /// The user's own first.
    pub fn all(&self) -> Vec<Layout> {
        self.layouts.iter().cloned().chain(presets()).collect()
    }

    pub fn find(&self, id: &str) -> Option<Layout> {
        self.all().into_iter().find(|l| l.id == id)
    }

    /// The layout of a machine, WASD while none was chosen.
    pub fn active_for(&self, machine: &str) -> Layout {
        let chosen = self.active.get(machine).and_then(|id| self.find(id));
        chosen.or_else(|| self.find("preset-wasd")).unwrap_or_default()
    }

    /// Returns the id it has now: a preset becomes a copy.
    pub fn save(&mut self, mut layout: Layout) -> String {
        layout.mend();
        if layout.id.is_empty() || layout.is_preset() {
            let id = (1..).map(|n| format!("user-{n}")).find(|id| self.layouts.iter().all(|l| l.id != *id));
            layout.id = id.unwrap_or_default();
        }
        let id = layout.id.clone();
        match self.layouts.iter_mut().find(|l| l.id == id) {
            Some(old) => *old = layout,
            None => self.layouts.push(layout),
        }
        id
    }

    pub fn delete(&mut self, id: &str) {
        self.layouts.retain(|l| l.id != id);
        self.active.retain(|_, active| active != id);
    }

    /// Presets of one game are one entry, the one without a gamepad first.
    pub fn groups(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        let own = self.layouts.len();
        for (i, layout) in self.all().into_iter().enumerate() {
            let name = layout.name.strip_suffix(')').and_then(|n| n.rsplit_once(" (")).map_or(layout.name.as_str(), |(name, _)| name).to_owned();
            if i < own {
                groups.push(Group { name: layout.name.clone(), variants: vec![layout] });
                continue;
            }
            match groups.iter_mut().skip(own).find(|g| g.name == name) {
                Some(group) if layout.uses_pad() => group.variants.push(layout),
                Some(group) => group.variants.insert(0, layout),
                None => groups.push(Group { name, variants: vec![layout] }),
            }
        }
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_whole() {
        let presets = presets();
        assert_eq!(presets.len(), 6);
        for preset in &presets {
            assert!(preset.is_preset() && preset.controls.len() > 3, "{}", preset.id);
            assert_eq!(preset.controls.iter().filter(|c| c.kind == Kind::Menu).count(), 1, "{}", preset.id);
            for name in preset.controls.iter().flat_map(|c| c.bind.iter().chain(&c.keys)) {
                assert!(keys::parse(name).is_some(), "{}: {name}", preset.id);
            }
            let mut again = preset.clone();
            again.mend();
            assert_eq!(again, *preset, "nothing is left to mend");
        }
    }

    #[test]
    fn a_code_brings_the_layout_back() {
        for preset in presets() {
            let back = Layout::from_code(&format!(" {}\n", preset.code())).unwrap();
            assert_eq!(back, Layout { id: String::new(), ..preset });
        }
        assert!(matches!(Layout::from_code("USBRIDGE-PAD1:???"), Err(CodeError::Unreadable)));
        assert!(matches!(Layout::from_code("hello"), Err(CodeError::Unreadable)));
        assert!(matches!(Layout::from_code(r#"{"controls": []}"#), Err(CodeError::Empty)));
    }

    #[test]
    fn what_a_newer_version_wrote_does_not_spoil_the_rest() {
        let code = r#"{"free": {"mode": "gyro"}, "controls": [
            {"type": "wheel", "x": 0.5}, {"type": "button", "bind": ["Q"], "mode": "burst", "x": 7}, {"type": "button", "bind": ["NOPE"]}]}"#;
        let layout = Layout::from_code(code).unwrap();
        assert_eq!(layout.free.mode, FreeMode::Pointer);
        let [button, menu] = layout.controls.as_slice() else { panic!("{:?}", layout.controls) };
        assert_eq!((button.mode, button.x, button.text().as_str()), (Mode::Hold, 1.0, "Q"));
        assert_eq!(menu.kind, Kind::Menu);
    }

    #[test]
    fn ids_are_given_once() {
        let button = |id: &str| Control { id: id.into(), ..Control::new(Kind::Button) };
        let mut layout = Layout { controls: vec![button("c0"), button(""), button("c0"), button("c1")], ..Layout::default() };
        layout.mend();
        let mut ids: Vec<_> = layout.controls.iter().map(|c| c.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5);
    }

    #[test]
    fn saving_a_preset_makes_a_copy() {
        let mut library = Library::default();
        let id = library.save(library.active_for("pc"));
        assert_ne!(id, "preset-wasd");
        library.active.insert("pc".into(), id.clone());
        let changed = Layout { name: "Mine".into(), ..library.active_for("pc") };
        assert_eq!(library.save(changed), id, "the same one again");
        assert_eq!((library.layouts.len(), library.active_for("pc").name.as_str()), (1, "Mine"));
        library.delete(&id);
        assert_eq!(library.active_for("pc").id, "preset-wasd");
        assert!(library.active.is_empty());
    }

    #[test]
    fn variants_of_a_game_are_one_entry() {
        let mut library = Library::default();
        library.save(Layout { id: String::new(), name: "GTA V (mine)".into(), ..library.active_for("") });
        let groups = library.groups();
        assert_eq!(groups.iter().map(|g| (g.name.as_str(), g.variants.len())).collect::<Vec<_>>(), [("GTA V (mine)", 1), ("GTA V", 2), ("Hollow Knight: Silksong", 2), ("Metin2", 1), ("WASD", 1)]);
        assert!(!groups[1].variants[0].uses_pad() && groups[1].variants[1].uses_pad());
    }

    #[test]
    fn a_control_stays_inside() {
        let mut control = Control { x: 1.0, y: 0.0, size: 50.0, ..Control::new(Kind::Button) };
        assert_eq!(control.middle((800.0, 400.0)), (775.0, 25.0));
        control.size = 900.0;
        assert_eq!(control.middle((800.0, 400.0)), (400.0, 200.0));
        control.resize(150.0);
        assert_eq!(control.percent().round(), 150.0);
    }
}
