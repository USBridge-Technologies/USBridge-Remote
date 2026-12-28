//! What the axes and buttons of a gamepad mean that is not like the one of an
//! Xbox. SDL's database says it of the pads it knows.

use super::State;

const DATABASE: &str = include_str!("../../../../../client/internal/platform/gamecontrollerdb_windows.txt");

/// The names SDL has for the buttons, with their flags in Limelight.h.
const BUTTONS: [(&str, u32); 15] = [
    ("dpup", 0x0001), ("dpdown", 0x0002), ("dpleft", 0x0004), ("dpright", 0x0008), ("start", 0x0010), ("back", 0x0020), ("leftstick", 0x0040), ("rightstick", 0x0080),
    ("leftshoulder", 0x0100), ("rightshoulder", 0x0200), ("guide", 0x0400), ("a", 0x1000), ("b", 0x2000), ("x", 0x4000), ("y", 0x8000),
];
/// For one the database does not know: the order an Xbox pad has.
const USUAL: &str = "0,,a:b0,b:b1,x:b2,y:b3,leftshoulder:b4,rightshoulder:b5,back:b6,start:b7,leftstick:b8,rightstick:b9,guide:b10,\
    dpup:h0.1,dpright:h0.2,dpdown:h0.4,dpleft:h0.8,leftx:a0,lefty:a1,lefttrigger:a2,rightx:a5,righty:a4,righttrigger:a3";
/// Windows numbers the axes after the third in the order of the pad's own
/// report. SDL's X, Y, Z, Rx, Ry, Rz among X, Y, Z, R, U, V, as measured on a
/// Razer Raiju.
const AXES: [usize; 6] = [0, 1, 2, 5, 4, 3];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Button(u32),
    /// `half` is 1 or -1 for one side of it only.
    Axis { index: usize, half: i8, inverted: bool },
    /// 1 up, 2 right, 4 down, 8 left.
    Hat(u8),
}

/// One reading. Axes go from -1 to 1.
#[derive(Debug, Clone, Copy, Default)]
pub struct Raw {
    pub axes: [f64; 6],
    pub buttons: u32,
    /// In hundredths of a degree, `None` in the middle.
    pub hat: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Mapping {
    pub name: String,
    parts: Vec<(String, Part)>,
}

fn part(text: &str) -> Option<Part> {
    let (half, text) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => (0, text),
    };
    let (inverted, text) = text.strip_suffix('~').map_or((false, text), |t| (true, t));
    if let Some(mask) = text.strip_prefix("h0.") {
        return mask.parse().ok().filter(|m| (1..=15).contains(m)).map(Part::Hat);
    }
    if let Some(index) = text.strip_prefix('b') {
        return index.parse().ok().map(Part::Button);
    }
    text.strip_prefix('a')?.parse().ok().map(|index| Part::Axis { index, half, inverted })
}

/// The same pads the DualShock 4 has as relatives.
fn is_dualshock(vendor: u16, product: u16) -> bool {
    matches!((vendor, product), (0x054C, 0x05C4 | 0x09CC | 0x0BA0) | (0x1532, 0x1000 | 0x1004 | 0x1007 | 0x1009 | 0x100A))
}

impl Mapping {
    fn read(line: &str) -> Option<Self> {
        let mut words = line.trim().split(',').skip(1);
        let name = words.next()?.to_owned();
        let parts = words.filter_map(|w| w.split_once(':')).filter_map(|(key, value)| Some((key.to_owned(), part(value)?))).collect();
        Some(Self { name, parts })
    }

    pub fn usual() -> Self {
        Self::read(USUAL).expect("a line of ours")
    }

    /// Pedals and flight sticks are in the database, too, and are no gamepads.
    pub fn known(vendor: u16, product: u16) -> Option<Self> {
        let [v, p] = [vendor, product].map(u16::swap_bytes);
        let key = format!("03000000{v:04x}0000{p:04x}");
        let whole = |m: &Self| ["a", "b", "leftx", "lefty", "rightx", "righty"].iter().all(|k| m.part(k).is_some());
        let mut found = DATABASE.lines().filter(|l| l.get(..key.len()).is_some_and(|start| start.eq_ignore_ascii_case(&key))).filter_map(Self::read).find(whole)?;
        if is_dualshock(vendor, product) && found.part("guide").is_none() {
            found.parts.push(("guide".into(), Part::Button(12)));
        }
        Some(found)
    }

    fn part(&self, key: &str) -> Option<Part> {
        self.parts.iter().find(|(k, _)| k == key).map(|(_, part)| *part)
    }

    pub fn state(&self, raw: &Raw) -> State {
        let mut buttons = BUTTONS.iter().filter(|(key, _)| self.part(key).is_some_and(|p| raw.pressed(p))).fold(0, |all, (_, flag)| all | flag);
        if BUTTONS[..4].iter().all(|(key, _)| self.part(key).is_none()) {
            let hat = raw.directions();
            buttons |= [(1, 0x0001), (4, 0x0002), (8, 0x0004), (2, 0x0008)].iter().filter(|(bit, _)| hat & bit != 0).fold(0, |all, (_, flag)| all | flag);
        }
        let stick = |key, sign: f64| (self.part(key).and_then(|p| raw.axis(p)).unwrap_or(0.0) * sign * 32767.0).round() as i16;
        let trigger = |key| (self.part(key).map_or(0.0, |p| raw.pull(p)) * 255.0).round() as u8;
        State {
            buttons,
            triggers: [trigger("lefttrigger"), trigger("righttrigger")],
            // Down is positive on the pad.
            left: [stick("leftx", 1.0), stick("lefty", -1.0)],
            right: [stick("rightx", 1.0), stick("righty", -1.0)],
        }
    }
}

impl Raw {
    fn directions(&self) -> u8 {
        let Some(degrees) = self.hat.map(|h| h / 100).filter(|d| *d < 360) else { return 0 };
        let mut all = if degrees <= 45 || degrees >= 315 { 1 } else { 0 };
        for (bit, from) in [(2, 45), (4, 135), (8, 225)] {
            if (from..=from + 90).contains(&degrees) {
                all |= bit;
            }
        }
        all
    }

    fn axis(&self, part: Part) -> Option<f64> {
        let Part::Axis { index, half, inverted } = part else { return None };
        let value = self.axes[*AXES.get(index)?].clamp(-1.0, 1.0);
        let value = if inverted { -value } else { value };
        Some(if half == 0 { value } else { (value * f64::from(half)).max(0.0) })
    }

    /// How far it is pressed, from 0 to 1.
    fn pull(&self, part: Part) -> f64 {
        match part {
            Part::Button(index) => f64::from(u8::from(self.buttons.checked_shr(index).unwrap_or(0) & 1 != 0)),
            Part::Hat(mask) => f64::from(u8::from(self.directions() & mask != 0)),
            // A whole one rests at its lowest.
            Part::Axis { half: 0, .. } => self.axis(part).map_or(0.0, |v| (v + 1.0) / 2.0),
            Part::Axis { .. } => self.axis(part).unwrap_or(0.0),
        }
    }

    fn pressed(&self, part: Part) -> bool {
        self.pull(part) > 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playstation_pad_is_read_by_its_own_layout() {
        let raiju = Mapping::known(0x1532, 0x1007).unwrap();
        assert!(raiju.name.contains("Raiju"));
        // Cross is its second button, and the PS button has been added.
        let rest = Raw { axes: [0.0, 0.0, 0.0, 0.0, -1.0, -1.0], ..Raw::default() };
        assert_eq!(raiju.state(&rest), State::default());
        assert_eq!(raiju.state(&Raw { buttons: 1 << 1 | 1 << 12, ..rest }).buttons, 0x1000 | 0x0400);
        let up = raiju.state(&Raw { axes: [1.0, -1.0, 0.0, 0.0, -1.0, 1.0], hat: Some(31500), ..rest });
        assert_eq!((up.left, up.buttons), ([32767, 32767], 0x0001 | 0x0004));
        assert_eq!(up.triggers, [255, 0]);
        assert!(Mapping::known(0xFFFF, 0xFFFE).is_none());
    }

    #[test]
    fn an_unknown_one_is_taken_for_an_xbox_pad() {
        let state = Mapping::usual().state(&Raw { axes: [0.0, 0.0, 1.0, 0.5, 1.0, -1.0], buttons: 0b1000_0001, hat: Some(9000) });
        assert_eq!(state, State { buttons: 0x1000 | 0x0010 | 0x0008, triggers: [255, 0], left: [0, 0], right: [16384, -32767] });
    }

    #[test]
    fn parts_are_read_with_their_signs() {
        assert_eq!(part("-a3~"), Some(Part::Axis { index: 3, half: -1, inverted: true }));
        assert_eq!((part("h0.4"), part("b11"), part("h1.4"), part("")), (Some(Part::Hat(4)), Some(Part::Button(11)), None, None));
    }
}
