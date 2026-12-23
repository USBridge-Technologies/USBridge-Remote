//! The monitor that is not there: the agent makes it for a client who wants
//! a desktop of its own size, and takes it away again.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use super::{Result, ScreenError};

/// `1920x1080@60`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}@{}", self.width, self.height, self.hz)
    }
}

impl FromStr for Shape {
    type Err = ScreenError;

    fn from_str(text: &str) -> Result<Self> {
        let parse = || {
            let (size, hz) = text.split_once('@')?;
            let (width, height) = size.split_once('x')?;
            let number = |part: &str| part.trim().parse().ok().filter(|n| (1..=16384).contains(n));
            Some(Self { width: number(width)?, height: number(height)?, hz: number(hz)? })
        };
        parse().ok_or_else(|| ScreenError::Failed(format!("{text:?} is no size: it should be like 1920x1080@60")))
    }
}

impl Shape {
    /// The one most like it: the size counts more than the rate.
    pub fn closest(self, all: impl IntoIterator<Item = Self>) -> Option<Self> {
        all.into_iter().min_by_key(|m| (m.width.abs_diff(self.width) + m.height.abs_diff(self.height), m.hz.abs_diff(self.hz)))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placed {
    pub name: String,
    pub x: i32,
    pub y: i32,
}

/// What was changed for it, and how it was before. Kept in a file: it has to
/// be undone even after a crash. The Go agent writes the same.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    pub gdi_name: String,
    pub friendly_name: String,
    pub device_path: String,
    pub mode: Shape,
    /// Where all monitors were before it became the primary one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layout: Vec<Placed>,
    /// What was on before it was left alone, in the words of the system.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub topology: String,
}

/// What it will be called, before it is there.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Named {
    pub output: String,
    pub name: String,
    /// The card it is on (Linux).
    pub card: String,
}

/// What is done is noted in `changes` at once, for it to be undone even if the
/// next step fails.
pub trait Maker {
    /// This computer can have one.
    fn can_make(&self) -> bool;
    fn named(&self) -> Result<Named>;
    fn attach(&self, shape: Shape, primary: bool, alone: bool, changes: &mut Changes) -> Result<()>;
    fn set_made_primary(&self, on: bool, changes: &mut Changes) -> Result<()>;
    /// Switches all others off. Does nothing if they are off, or if there is
    /// no virtual one to look at.
    fn leave_alone(&self, changes: &mut Changes) -> Result<()>;
    /// Switches those on again.
    fn bring_back(&self, changes: &mut Changes) -> Result<()>;
    /// All as it was, and the virtual one gone. Also without any changes
    /// known, if it was forgotten.
    fn undo(&self, changes: Changes) -> Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_is_written_as_it_is_read() {
        let shape: Shape = "2560x1440@120".parse().unwrap();
        assert_eq!((shape, shape.to_string().as_str()), (Shape { width: 2560, height: 1440, hz: 120 }, "2560x1440@120"));
        for wrong in ["", "1920x1080", "1920@60", "0x1080@60", "axb@c", "99999x1@60"] {
            assert!(wrong.parse::<Shape>().is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_size_counts_more_than_the_rate() {
        let all = ["1920x1080@240", "2560x1440@60", "2560x1440@144"].map(|s| s.parse::<Shape>().unwrap());
        let closest = |shape: &str| shape.parse::<Shape>().unwrap().closest(all).unwrap().to_string();
        assert_eq!(closest("2560x1440@120"), "2560x1440@144");
        assert_eq!(closest("2000x1100@60"), "1920x1080@240");
        assert_eq!(Shape::default().closest([]), None);
    }

    #[test]
    fn reads_what_the_go_agent_left() {
        let go = r#"{"gdi_name":"\\\\.\\DISPLAY9","friendly_name":"VDD by MTT","device_path":"p","mode":{"width":1920,"height":1080,"hz":60},"layout":[{"name":"a","x":0,"y":-5}]}"#;
        let changes: Changes = serde_json::from_str(go).unwrap();
        assert_eq!((changes.mode.hz, changes.layout[0].y, changes.topology.as_str()), (60, -5, ""));
        assert_eq!(serde_json::to_string(&changes).unwrap(), go);
    }
}
