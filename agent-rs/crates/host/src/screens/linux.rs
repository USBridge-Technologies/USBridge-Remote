//! Linux: the plugs of the graphics cards, and what KDE lets one do with the
//! monitors. Other desktops have no common way.

#[path = "linux_made.rs"]
mod made;

pub(super) use made::RULE;

use std::{fs, path::Path, process::Command};

use serde::Deserialize;

use super::{Area, Monitor, Picture, Plug, Result, ScreenError, Screens};

#[derive(Default)]
pub struct System {}

const CARDS: &str = "/sys/class/drm";

#[derive(Default, Deserialize)]
#[serde(default)]
struct Size {
    width: i32,
    height: i32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Place {
    x: i32,
    y: i32,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Mode {
    id: String,
    #[serde(rename = "refreshRate")]
    refresh: f64,
    size: Size,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Output {
    id: u32,
    name: String,
    enabled: bool,
    connected: bool,
    priority: u32,
    size: Size,
    pos: Place,
    modes: Vec<Mode>,
}

impl Output {
    fn is_ours(&self) -> bool {
        self.name.starts_with("Virtual-") && !plugs(Path::new(CARDS)).iter().any(|p| p.name.ends_with(&format!("-{}", self.name)))
    }
}

/// A made up card has the monitors we make, but the only screen of a virtual
/// machine has the same name.
fn is_made_up(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.contains("-Virtual-") && !folder.canonicalize().is_ok_and(|p| p.to_string_lossy().contains("/pci"))
}

fn outputs(json: &[u8]) -> Result<Vec<Output>> {
    #[derive(Deserialize)]
    struct All {
        outputs: Vec<Output>,
    }
    let all: All = serde_json::from_slice(json).map_err(|e| ScreenError::from("KDE's answer about the monitors makes no sense", e))?;
    Ok(all.outputs.into_iter().filter(|o| o.connected).collect())
}

/// KDE's own tool for its monitors.
fn kde(args: &[String]) -> Result<Vec<u8>> {
    let answer = Command::new("kscreen-doctor").args(args).output().map_err(|_| ScreenError::Unsupported)?;
    if answer.status.success() { Ok(answer.stdout) } else { Err(ScreenError::from("KDE did not take the change", String::from_utf8_lossy(&answer.stderr).trim())) }
}

fn now() -> Result<Vec<Output>> {
    outputs(&kde(&["-j".into()])?)
}

fn find<'a>(all: &'a [Output], id: &str) -> Result<&'a Output> {
    all.iter().find(|o| o.name == id).ok_or(ScreenError::NotFound)
}

fn size(line: &str) -> Option<(u32, u32)> {
    let (width, height) = line.trim().split_once('x')?;
    // Interlaced ones end in `i`.
    let height = height.trim_end_matches('i');
    Some((width.parse().ok()?, height.parse().ok()?)).filter(|(w, h)| *w > 0 && *h > 0)
}

/// Those with a real monitor.
fn plugs(cards: &Path) -> Vec<Plug> {
    let mut names: Vec<_> = fs::read_dir(cards).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains('-')).collect();
    names.sort();
    names.into_iter().filter_map(|name| {
        let folder = cards.join(&name);
        let read = |file| fs::read_to_string(folder.join(file)).unwrap_or_default();
        if read("status").trim() != "connected" || is_made_up(&folder) {
            return None;
        }
        let mut sizes = Vec::new();
        for size in read("modes").lines().filter_map(size) {
            if !sizes.contains(&size) {
                sizes.push(size);
            }
        }
        (!sizes.is_empty()).then_some(Plug { name, sizes, from_x11: false })
    }).collect()
}

/// ` 0: +*DP-1 2560/597x1440/336+0+0  DP-1`
fn from_x11(list: &str) -> Vec<Plug> {
    let pixels = |text: &str| text.split('/').next()?.parse().ok();
    list.lines().skip(1).filter_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (width, height) = words.get(2)?.split_once('x')?;
        Some(Plug { name: words.last()?.to_string(), sizes: vec![(pixels(width)?, pixels(height)?)], from_x11: true })
    }).collect()
}

impl Screens for System {
    fn list(&self) -> Result<Vec<Monitor>> {
        Ok(now()?.into_iter().map(|o| {
            let area = if o.enabled { Area { x: o.pos.x, y: o.pos.y, width: o.size.width, height: o.size.height } } else { Area::default() };
            Monitor {
                ours: o.is_ours(),
                on: o.enabled,
                primary: o.enabled && o.priority == 1,
                output: if o.enabled { o.name.clone() } else { String::new() },
                area,
                size: (area.width as u32, area.height as u32),
                id: o.name.clone(),
                name: o.name,
            }
        }).collect())
    }

    fn set_on(&self, id: &str, on: bool) -> Result<()> {
        let all = now()?;
        if find(&all, id)?.enabled == on {
            return Ok(());
        }
        if !on && all.iter().filter(|o| o.enabled).count() == 1 {
            return Err(ScreenError::LastOne);
        }
        kde(&[format!("output.{id}.{}", if on { "enable" } else { "disable" })]).map(drop)
    }

    fn make_primary(&self, id: &str) -> Result<()> {
        let all = now()?;
        let output = find(&all, id)?;
        let mut args = vec![format!("output.{id}.priority.1")];
        if !output.enabled {
            args.insert(0, format!("output.{id}.enable"));
        } else if output.priority == 1 {
            return Ok(());
        }
        kde(&args).map(drop)
    }

    fn plugs(&self) -> Vec<Plug> {
        let plugs = plugs(Path::new(CARDS));
        if !plugs.is_empty() {
            return plugs;
        }
        let answer = Command::new("xrandr").arg("--listactivemonitors").output();
        answer.map(|a| from_x11(&String::from_utf8_lossy(&a.stdout))).unwrap_or_default()
    }

    /// Only the streamer may look at the screen here: the desktop asks the
    /// user each time somebody else wants to.
    fn picture(&self, _: Option<Area>) -> Result<Picture> {
        Err(ScreenError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugs_with_a_monitor_are_found() {
        let folder = std::env::temp_dir().join(format!("usbridge-plugs-{}", std::process::id()));
        for (name, status, modes) in [("card1-DP-2", "connected", "2560x1440\n2560x1440\n1920x1080i\n"), ("card1-HDMI-A-1", "disconnected", ""), ("card2-Virtual-1", "connected", "1920x1080\n"), ("card1", "", ""), ("version", "", "")] {
            fs::create_dir_all(folder.join(name)).unwrap();
            fs::write(folder.join(name).join("status"), status).unwrap();
            fs::write(folder.join(name).join("modes"), modes).unwrap();
        }
        let found = plugs(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [Plug { name: "card1-DP-2".into(), sizes: vec![(2560, 1440), (1920, 1080)], from_x11: false }]);
    }

    #[test]
    fn x11_tells_when_the_card_does_not() {
        let list = "Monitors: 2\n 0: +*DP-1 2560/597x1440/336+0+0  DP-1\n 1: +HDMI-1 1920/480x1080/270+2560+0  HDMI-1\n";
        let found = from_x11(list);
        assert_eq!((found.len(), found[1].name.as_str(), found[0].sizes[0]), (2, "HDMI-1", (2560, 1440)));
    }

    #[test]
    fn kde_tells_what_is_plugged_in() {
        let all = outputs(br#"{"outputs":[{"id":1,"name":"DP-1","connected":true,"enabled":true,"priority":1,"size":{"width":2560,"height":1440},"pos":{"x":0,"y":0}},{"name":"DP-2","connected":false}],"screen":{}}"#).unwrap();
        assert_eq!((all.len(), all[0].priority, all[0].size.width), (1, 1, 2560));
        assert!(matches!(find(&all, "DP-2"), Err(ScreenError::NotFound)));
    }
}
