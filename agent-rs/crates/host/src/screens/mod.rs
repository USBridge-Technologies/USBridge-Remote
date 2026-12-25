//! The monitors of this computer: which there are, which are on, and what
//! they show.

pub mod driver;
pub mod made;
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;

use std::sync::{Arc, Mutex, PoisonError};

#[cfg(target_os = "macos")]
pub(crate) use platform::main_area;
#[cfg(target_os = "linux")]
pub(crate) use platform::is_x11;

use made::{Changes, Maker, Named, Shape};

pub type Result<T, E = ScreenError> = std::result::Result<T, E>;

/// Places on a screen are told from 0 to this.
pub const FAR: u16 = 32767;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ScreenError {
    #[error("this desktop does not let programs do that to its monitors")]
    Unsupported,
    #[error("there is no such monitor")]
    NotFound,
    #[error("this is the only monitor that is on")]
    LastOne,
    #[error("{0}")]
    Failed(String),
}

impl ScreenError {
    fn from(what: &str, why: impl std::fmt::Display) -> Self {
        Self::Failed(format!("{what}: {why}"))
    }
}

/// A screen among all of them, in real pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    /// The pixel at a place told from 0 to `FAR`.
    pub fn at(self, x: u16, y: u16) -> (i32, i32) {
        let along = |place: u16, length: i32| (i64::from(place.min(FAR)) * i64::from((length - 1).max(0)) / i64::from(FAR)) as i32;
        (self.x + along(x, self.width), self.y + along(y, self.height))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Monitor {
    /// Stays the same when it is switched off and on.
    pub id: String,
    pub name: String,
    pub on: bool,
    pub primary: bool,
    /// Made by the agent, not something one can look at.
    pub ours: bool,
    /// What the system calls the picture sent to it, while it is on.
    pub output: String,
    pub area: Area,
    /// The most pixels it can show.
    pub size: (u32, u32),
}

impl Monitor {
    /// What to call it. Windows knows some only as `\\.\DISPLAY1`.
    pub fn title(&self) -> String {
        const DEVICE: &str = r"\\.\";
        let number = || self.output.strip_prefix(r"\\.\DISPLAY").filter(|n| !n.is_empty()).map(|n| format!("Display {n}"));
        match self.name.as_str() {
            name if !name.is_empty() && !name.starts_with(DEVICE) => name.to_owned(),
            name => number().unwrap_or_else(|| if name.is_empty() { "Display".into() } else { name.to_owned() }),
        }
    }
}

/// A plug of a graphics card with something in it (Linux).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plug {
    /// `card1-DP-2`, or what X11 calls it.
    pub name: String,
    pub sizes: Vec<(u32, u32)>,
    /// Known only from X11, not from the card.
    pub from_x11: bool,
}

/// PNG.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

/// All of this may take a while.
pub trait Screens: Maker + Send {
    fn list(&self) -> Result<Vec<Monitor>>;
    fn set_on(&self, id: &str, on: bool) -> Result<()>;
    /// Switches it on, too.
    fn make_primary(&self, id: &str) -> Result<()>;
    fn plugs(&self) -> Vec<Plug> {
        Vec::new()
    }
    /// What is on the screen now: there, or on the main one.
    fn picture(&self, of: Option<Area>) -> Result<Picture>;
}

impl Picture {
    /// Every fourth pixel in both directions says enough: how bright it is.
    fn sample(&self) -> Result<(u32, u32, Vec<i32>)> {
        let failed = |e| ScreenError::from("a picture cannot be read", e);
        let mut decoder = png::Decoder::new(self.png.as_slice());
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(failed)?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).map_err(failed)?;
        let size = info.color_type.samples();
        let bright = |pixel: &[u8]| match pixel {
            [r, g, b, ..] => (299 * i32::from(*r) + 587 * i32::from(*g) + 114 * i32::from(*b)) / 1000,
            [gray, ..] => i32::from(*gray),
            [] => 0,
        };
        let samples = pixels[..info.buffer_size()].chunks_exact(info.line_size).step_by(4).flat_map(|line| line.chunks_exact(size).step_by(4).map(bright)).collect();
        Ok((info.width, info.height, samples))
    }

    /// How much of it looks different on the other one, in percent.
    pub fn changed(&self, other: &Self) -> Result<f64> {
        /// Less than this is noise.
        const NOISE: i32 = 12;
        let ((width, height, one), (w, h, two)) = (self.sample()?, other.sample()?);
        if (width, height) != (w, h) {
            return Ok(100.0);
        }
        let changed = one.iter().zip(&two).filter(|(a, b)| (*a - *b).abs() > NOISE).count();
        Ok(changed as f64 * 100.0 / one.len().max(1) as f64)
    }
}

/// From blue, green, red and nothing for each pixel.
#[cfg(any(windows, target_os = "linux"))]
fn encode(width: u32, height: u32, pixels: &[u8]) -> Result<Picture> {
    let colors: Vec<u8> = pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_compression(png::Compression::Fast);
    let written = encoder.write_header().and_then(|mut w| w.write_image_data(&colors));
    written.map_err(|e| ScreenError::from("no picture could be made", e))?;
    Ok(Picture { width, height, png })
}

pub fn real() -> Box<dyn Screens> {
    Box::new(platform::System::default())
}

/// Monitors that are not there, for tests.
#[derive(Clone, Default)]
pub struct Stage(pub Arc<Mutex<Vec<Monitor>>>);

impl Stage {
    /// The first is the primary one, and all are on.
    pub fn with(names: &[&str]) -> Self {
        let monitors = names.iter().enumerate().map(|(n, name)| Monitor {
            id: format!("id-{name}"),
            name: (*name).into(),
            on: true,
            primary: n == 0,
            ours: false,
            output: format!(r"\\.\DISPLAY{}", n + 1),
            area: Area { x: n as i32 * 1920, y: 0, width: 1920, height: 1080 },
            size: (1920, 1080),
        });
        Self(Arc::new(Mutex::new(monitors.collect())))
    }

    fn change<T>(&self, id: &str, change: impl FnOnce(&mut Vec<Monitor>, usize) -> Result<T>) -> Result<T> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = all.iter().position(|m| m.id == id).ok_or(ScreenError::NotFound)?;
        change(&mut all, at)
    }
}

impl Screens for Stage {
    fn list(&self) -> Result<Vec<Monitor>> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }

    fn set_on(&self, id: &str, on: bool) -> Result<()> {
        self.change(id, |all, at| {
            if !on && all.iter().filter(|m| m.on).count() == 1 && all[at].on {
                return Err(ScreenError::LastOne);
            }
            all[at].on = on;
            Ok(())
        })
    }

    fn make_primary(&self, id: &str) -> Result<()> {
        self.change(id, |all, at| {
            all.iter_mut().for_each(|m| m.primary = false);
            (all[at].on, all[at].primary) = (true, true);
            Ok(())
        })
    }

    fn picture(&self, of: Option<Area>) -> Result<Picture> {
        let Area { width, height, .. } = of.unwrap_or(Area { width: 1920, height: 1080, ..Area::default() });
        Ok(Picture { width: width as u32, height: height as u32, png: b"png".to_vec() })
    }
}

impl Stage {
    fn made(&self, all: &[Monitor]) -> Option<usize> {
        all.iter().position(|m| m.ours && m.on)
    }
}

impl Maker for Stage {
    /// If there is one of ours, on or off.
    fn can_make(&self) -> bool {
        self.list().is_ok_and(|all| all.iter().any(|m| m.ours))
    }

    fn named(&self) -> Result<Named> {
        let all = self.list()?;
        let ours = all.iter().find(|m| m.ours).ok_or(ScreenError::NotFound)?;
        Ok(Named { output: ours.output.clone(), name: ours.name.clone(), card: String::new() })
    }

    fn attach(&self, shape: Shape, primary: bool, alone: bool, changes: &mut Changes) -> Result<()> {
        let id = self.list()?.into_iter().find(|m| m.ours).ok_or(ScreenError::NotFound)?.id;
        self.change(&id, |all, at| {
            (all[at].on, all[at].size) = (true, (shape.width, shape.height));
            Ok(())
        })?;
        changes.mode = shape;
        if primary {
            self.set_made_primary(true, changes)?;
        }
        if alone { self.leave_alone(changes) } else { Ok(()) }
    }

    fn set_made_primary(&self, on: bool, _: &mut Changes) -> Result<()> {
        let all = self.list()?;
        let wanted = if on { self.made(&all) } else { all.iter().position(|m| !m.ours) };
        self.make_primary(&all[wanted.ok_or(ScreenError::NotFound)?].id)
    }

    fn leave_alone(&self, changes: &mut Changes) -> Result<()> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if self.made(&all).is_some() {
            for monitor in all.iter_mut().filter(|m| !m.ours && m.on) {
                monitor.on = false;
                changes.topology += &monitor.id;
                changes.topology.push(',');
            }
        }
        Ok(())
    }

    fn bring_back(&self, changes: &mut Changes) -> Result<()> {
        std::mem::take(&mut changes.topology).split_terminator(',').try_for_each(|id| self.set_on(id, true))
    }

    fn undo(&self, mut changes: Changes) -> Result<()> {
        self.bring_back(&mut changes)?;
        self.set_made_primary(false, &mut changes)?;
        self.0.lock().unwrap_or_else(PoisonError::into_inner).iter_mut().filter(|m| m.ours).for_each(|m| m.on = false);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_monitor_has_a_name_for_people() {
        let title = |name: &str, output: &str| Monitor { name: name.into(), output: output.into(), ..Monitor::default() }.title();
        assert_eq!(title("DELL U2720Q", r"\\.\DISPLAY1"), "DELL U2720Q");
        assert_eq!(title(r"\\.\DISPLAY2", r"\\.\DISPLAY2"), "Display 2");
        assert_eq!(title("", ""), "Display");
    }

    #[test]
    fn sees_what_changed() {
        let picture = |width: u32, white: usize| {
            let mut png = Vec::new();
            let mut encoder = png::Encoder::new(&mut png, width, 16);
            encoder.set_color(png::ColorType::Rgb);
            let pixels: Vec<u8> = (0..width as usize * 16).flat_map(|n| [if n < white { 255 } else { 0 }; 3]).collect();
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
            Picture { width, height: 16, png }
        };
        assert_eq!(picture(16, 0).changed(&picture(16, 0)).unwrap(), 0.0);
        assert_eq!(picture(16, 0).changed(&picture(16, 128)).unwrap(), 50.0);
        assert_eq!(picture(16, 0).changed(&picture(8, 0)).unwrap(), 100.0);
        assert!(Picture::default().changed(&picture(8, 0)).is_err());
    }

    /// Looks only.
    #[test]
    fn this_computer_can_be_asked() {
        if let Ok(monitors) = real().list() {
            // Two may show the same picture.
            let mut main = monitors.iter().filter(|m| m.primary).map(|m| m.area);
            let first = main.next();
            assert!(main.all(|area| Some(area) == first), "{monitors:?}");
            assert!(monitors.iter().all(|m| !m.id.is_empty() && (!m.on || m.area.width > 0)), "{monitors:?}");
        }
    }
}
