//! Linux: who arranges the monitors. KDE has a tool for it, GNOME a call on
//! the bus, and X11 has `xrandr` under any desktop.

use std::{env, process::Command};

use serde::Deserialize;

use super::{Result, ScreenError, gnome};

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Place {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Mode {
    pub id: String,
    #[serde(rename = "refreshRate")]
    pub refresh: f64,
    pub size: Size,
}

/// As KDE's tool tells of it.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Output {
    pub id: u32,
    pub name: String,
    pub enabled: bool,
    pub connected: bool,
    /// 1 is the primary one.
    pub priority: u32,
    pub size: Size,
    pub pos: Place,
    pub modes: Vec<Mode>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    On(String),
    Off(String),
    /// Has to be on.
    Primary(String),
    /// The name of an output, and of a mode of it.
    Mode(String, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Kde,
    Gnome,
    X11,
}

pub fn is_x11() -> bool {
    let is = |name: &str, what: &str| env::var(name).is_ok_and(|v| v.eq_ignore_ascii_case(what));
    env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) && env::var_os("WAYLAND_DISPLAY").is_none_or(|d| d.is_empty()) && !is("XDG_SESSION_TYPE", "wayland")
}

fn run(program: &str, args: &[String]) -> Result<Vec<u8>> {
    let answer = Command::new(program).args(args).output().map_err(|_| ScreenError::Unsupported)?;
    if answer.status.success() { Ok(answer.stdout) } else { Err(ScreenError::from("the desktop did not take the change", String::from_utf8_lossy(&answer.stderr).trim())) }
}

fn from_kde(json: &[u8]) -> Result<Vec<Output>> {
    #[derive(Deserialize)]
    struct All {
        outputs: Vec<Output>,
    }
    let all: All = serde_json::from_slice(json).map_err(|e| ScreenError::from("KDE's answer about the monitors makes no sense", e))?;
    Ok(all.outputs.into_iter().filter(|o| o.connected).collect())
}

/// What `xrandr --query` prints. A mode is called by its name and rate.
fn from_xrandr(text: &str) -> Vec<Output> {
    let mut all: Vec<Output> = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if !line.starts_with([' ', '\t']) {
            if words.get(1) == Some(&"connected") {
                let primary = words.get(2) == Some(&"primary");
                let area = words.get(if primary { 3 } else { 2 }).and_then(|w| area(w));
                let (size, pos) = area.clone().unwrap_or_default();
                all.push(Output { id: all.len() as u32, name: words[0].into(), enabled: area.is_some(), connected: true, priority: if primary { 1 } else { 0 }, size, pos, modes: Vec::new() });
            } else if words.first().is_some_and(|w| *w != "Screen") {
                // The modes of a plug with nothing in it are nobody's.
                all.push(Output::default());
            }
        } else if let (Some(output), Some((name, rates))) = (all.last_mut(), words.split_first()) {
            let Some(size) = name.split_once('x').and_then(|(w, h)| Some(Size { width: w.parse().ok()?, height: h.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()? })) else { continue };
            output.modes.extend(rates.iter().filter_map(|rate| {
                let rate = rate.trim_end_matches(['*', '+']);
                Some(Mode { id: format!("{name}@{rate}"), refresh: rate.parse().ok()?, size: size.clone() })
            }));
        }
    }
    all.retain(|o| o.connected);
    // Without a primary one the first is where everything opens.
    if !all.iter().any(|o| o.priority == 1)
        && let Some(first) = all.iter_mut().find(|o| o.enabled)
    {
        first.priority = 1;
    }
    all
}

/// `2560x1440+1920+0`, and nothing that is off has one.
fn area(text: &str) -> Option<(Size, Place)> {
    let (width, rest) = text.split_once('x')?;
    let (height, rest) = rest.split_once('+')?;
    let (x, y) = rest.split_once('+')?;
    Some((Size { width: width.parse().ok()?, height: height.parse().ok()? }, Place { x: x.parse().ok()?, y: y.parse().ok()? }))
}

fn for_kde(changes: &[Change]) -> Vec<String> {
    changes.iter().map(|change| match change {
        Change::On(name) => format!("output.{name}.enable"),
        Change::Off(name) => format!("output.{name}.disable"),
        Change::Primary(name) => format!("output.{name}.priority.1"),
        Change::Mode(name, mode) => format!("output.{name}.mode.{mode}"),
    }).collect()
}

fn for_xrandr(changes: &[Change], all: &[Output]) -> Vec<String> {
    // Beside the others, or it would show what the first one does.
    let mut right = all.iter().filter(|o| o.enabled && !changes.contains(&Change::Off(o.name.clone()))).max_by_key(|o| o.pos.x + o.size.width).map(|o| o.name.as_str());
    let mut args: Vec<&str> = Vec::new();
    for change in changes {
        match change {
            Change::On(name) => {
                args.extend(["--output", name, "--auto"]);
                if let Some(other) = right.replace(name) {
                    args.extend(["--right-of", other]);
                }
            }
            Change::Off(name) => args.extend(["--output", name, "--off"]),
            Change::Primary(name) => args.extend(["--output", name, "--primary"]),
            Change::Mode(name, mode) => {
                let (mode, rate) = mode.rsplit_once('@').unwrap_or((mode, "60"));
                args.extend(["--output", name, "--mode", mode, "--rate", rate]);
            }
        }
    }
    args.into_iter().map(str::to_owned).collect()
}

impl Desktop {
    /// Who can be asked, and the monitors.
    pub fn find() -> Result<(Self, Vec<Output>)> {
        if gnome::is_here() {
            return Ok((Self::Gnome, gnome::outputs()?));
        }
        match Self::Kde.outputs() {
            Ok(all) if !all.is_empty() => Ok((Self::Kde, all)),
            _ if is_x11() => Ok((Self::X11, Self::X11.outputs()?)),
            other => other.map(|all| (Self::Kde, all)),
        }
    }

    pub fn outputs(self) -> Result<Vec<Output>> {
        match self {
            Self::Kde => from_kde(&run("kscreen-doctor", &["-j".into()])?),
            Self::Gnome => gnome::outputs(),
            Self::X11 => Ok(from_xrandr(&String::from_utf8_lossy(&run("xrandr", &["--query".into()])?))),
        }
    }

    /// All of them at once.
    pub fn change(self, changes: &[Change]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        match self {
            Self::Kde => run("kscreen-doctor", &for_kde(changes)).map(drop),
            Self::Gnome => gnome::change(changes),
            Self::X11 => run("xrandr", &for_xrandr(changes, &self.outputs()?)).map(drop),
        }
    }

    /// Only newer versions of KDE can do it.
    pub fn add_mode(self, output: &Output, width: u32, height: u32, hz: u32) -> Result<()> {
        if self != Self::Kde {
            return Err(ScreenError::Unsupported);
        }
        run("kscreen-doctor", &[format!("output.{}.addCustomMode.{width}.{height}.{}.reduced", output.id, hz * 1000)]).map(drop)
    }
}

#[cfg(test)]
pub(super) fn kde_outputs(json: &[u8]) -> Vec<Output> {
    from_kde(json).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "Screen 0: minimum 320 x 200, current 4480 x 1440, maximum 16384 x 16384\nHDMI-1 connected 1920x1080+0+0 (normal left inverted right x axis y axis) 480mm x 270mm\n   1920x1080     60.00*+  59.94    50.00\n   1280x720      60.00\nDP-1 connected primary 2560x1440+1920+0 597mm x 336mm\n   2560x1440    143.97*+  59.95\n   2560x1440i    59.90\nDP-2 connected (normal left inverted right x axis y axis)\n   1024x768      60.00\nDP-3 disconnected (normal left inverted right x axis y axis)\n   800x600       60.32\n";

    #[test]
    fn xrandr_tells_what_is_plugged_in() {
        let all = from_xrandr(TWO);
        assert_eq!(all.iter().map(|o| (o.name.as_str(), o.enabled, o.priority)).collect::<Vec<_>>(), [("HDMI-1", true, 0), ("DP-1", true, 1), ("DP-2", false, 0)]);
        assert_eq!((all[1].pos.x, all[1].size.height, all[0].modes.len(), all[2].modes.len()), (1920, 1440, 4, 1));
        assert_eq!((all[1].modes[0].id.as_str(), all[1].modes[0].refresh), ("2560x1440@143.97", 143.97));
        assert_eq!(from_xrandr(&TWO.replace(" primary", ""))[0].priority, 1);
    }

    #[test]
    fn xrandr_is_told_all_at_once() {
        let told = |changes: &[Change]| for_xrandr(changes, &from_xrandr(TWO)).join(" ");
        assert_eq!(told(&[Change::On("DP-2".into()), Change::Primary("DP-2".into())]), "--output DP-2 --auto --right-of DP-1 --output DP-2 --primary");
        assert_eq!(told(&[Change::Off("DP-1".into()), Change::On("DP-2".into())]), "--output DP-1 --off --output DP-2 --auto --right-of HDMI-1");
        assert_eq!(told(&[Change::Mode("DP-1".into(), "2560x1440@59.95".into())]), "--output DP-1 --mode 2560x1440 --rate 59.95");
    }

    #[test]
    fn kde_is_told_all_at_once() {
        assert_eq!(for_kde(&[Change::On("DP-1".into()), Change::Mode("DP-1".into(), "3".into()), Change::Primary("DP-1".into())]), ["output.DP-1.enable", "output.DP-1.mode.3", "output.DP-1.priority.1"]);
    }
}
