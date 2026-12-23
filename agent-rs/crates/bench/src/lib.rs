//! What the streamer benchmark puts on the screen: a drive that moves
//! everywhere, at the same places each time, with the time each frame was
//! drawn at. The agent starts itself for it, so nothing has to be installed.

use std::{fmt, str::FromStr};

mod clock;
mod font;
mod frame;
mod idle;
mod paint;
mod road;
mod scene;
mod window;

/// As first argument, it makes the agent show the picture.
pub const NAME: &str = "bench-render";
/// More than most streams have, so that the picture is never what limits them.
pub const FPS: u32 = 120;
/// Of its window.
pub const TITLE: &str = "USBridge Benchmark";

#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    #[error("{0}")]
    Argument(String),
    #[error("the window for the picture cannot be opened: {0}")]
    Window(String),
    #[error("the graphics driver cannot draw it: {0}")]
    Graphics(String),
}

/// A place on the desktop, in real pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{},{}", self.x, self.y, self.width, self.height)
    }
}

impl FromStr for Place {
    type Err = BenchError;

    fn from_str(text: &str) -> Result<Self, BenchError> {
        let numbers: Option<Vec<i32>> = text.split(',').map(|n| n.trim().parse().ok()).collect();
        match numbers.as_deref() {
            Some(&[x, y, width, height]) if width > 0 && height > 0 => Ok(Self { x, y, width: width.unsigned_abs(), height: height.unsigned_abs() }),
            _ => Err(BenchError::Argument(format!("{text:?} is not x,y,width,height"))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub fps: u32,
    /// None is the main monitor.
    pub place: Option<Place>,
    /// What the desktop calls the monitor, or how that begins. It counts more
    /// than the place.
    pub output: Option<String>,
    /// Whose time to show: `/api/bench/time` of a KVM.
    pub sync: Option<String>,
    /// On the number plate of the car: which streamer is measured.
    pub plate: String,
}

impl Default for Options {
    fn default() -> Self {
        Self { fps: FPS, place: None, output: None, sync: None, plate: "USBRIDGE".into() }
    }
}

impl Options {
    /// Everything after the program, for whoever starts it.
    pub fn arguments(&self) -> Vec<String> {
        let mut all = vec![NAME.to_owned(), "-fps".into(), self.fps.to_string(), "-plate".into(), self.plate.clone()];
        if let Some(place) = self.place {
            all.extend(["-rect".into(), place.to_string()]);
        }
        if let Some(output) = &self.output {
            all.extend(["-output".into(), output.clone()]);
        }
        if let Some(sync) = &self.sync {
            all.extend(["-sync".into(), sync.clone()]);
        }
        all
    }

    /// From what follows [`NAME`].
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, BenchError> {
        let mut options = Self::default();
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let value = arguments.next().ok_or_else(|| BenchError::Argument(format!("{argument} needs a value")))?;
            match argument.trim_start_matches('-') {
                "fps" => options.fps = value.parse().ok().filter(|fps| (1..=1000).contains(fps)).ok_or_else(|| BenchError::Argument(format!("{value:?} is not a number of frames per second")))?,
                "rect" => options.place = Some(value.parse()?),
                "output" => options.output = Some(value),
                "sync" => options.sync = Some(value),
                "plate" => options.plate = plate(&value),
                _ => return Err(BenchError::Argument(format!("unknown argument {argument:?}"))),
            }
        }
        Ok(options)
    }
}

/// A streamer's name, short enough for a number plate.
pub fn plate(streamer: &str) -> String {
    const KNOWN: [(&str, &str); 7] = [("punkt", "PUNKTFNK"), ("vibe", "VIBEPOLLO"), ("ruby", "RUBYLIGHT"), ("sunsh", "SUNSHINE"), ("apollo", "APOLLO"), ("rust", "USBRIDGE"), ("usbrid", "USBRIDGE")];
    let name = streamer.trim().to_lowercase();
    match KNOWN.iter().find(|(part, _)| name.contains(part)) {
        Some((_, plate)) => (*plate).to_owned(),
        None if name.is_empty() => "USBRIDGE".into(),
        None => name.to_uppercase().chars().take(9).collect(),
    }
}

/// Shows the picture until its window is closed. Once it is there, a line with
/// its place is printed.
pub fn run(options: Options) -> Result<(), BenchError> {
    let clock = match &options.sync {
        Some(url) => clock::Clock::of(url).ok_or_else(|| BenchError::Argument(format!("{url:?} is not an address of a clock")))?,
        None => clock::Clock::own(),
    };
    // The desktop would dim the screen, and with it what is measured.
    let _awake = idle::keep_awake();
    window::show(options, clock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_come_back() {
        let options = Options { fps: 240, place: Some(Place { x: -1920, y: 0, width: 1920, height: 1080 }), output: Some("DP-2".into()), sync: Some("http://10.0.0.5:8080/api/bench/time".into()), plate: "VIBEPOLLO".into() };
        let arguments = options.arguments();
        assert_eq!(arguments[0], NAME);
        assert_eq!(Options::parse(arguments.into_iter().skip(1)).unwrap(), options);
        for wrong in [["-rect", "1,2,3"], ["-rect", "0,0,0,5"], ["-fps", "0"], ["-what", "1"]] {
            assert!(Options::parse(wrong.map(String::from)).is_err(), "{wrong:?}");
        }
        assert!(Options::parse(["-fps".to_owned()]).is_err());
    }

    #[test]
    fn plates_are_short() {
        let of = [("rustshine", "USBRIDGE"), ("punktfunk", "PUNKTFNK"), ("Vibepollo", "VIBEPOLLO"), ("", "USBRIDGE"), ("something else", "SOMETHING")];
        for (name, expected) in of {
            assert_eq!(plate(name), expected);
        }
    }
}
