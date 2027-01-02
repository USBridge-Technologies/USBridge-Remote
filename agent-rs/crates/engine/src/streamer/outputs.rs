//! What the streamer captures: which monitors it knows, and which one it is
//! told to take. Each has its own names for them.

use std::{fs, io, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use usbridge_agent_host::screens::made::Named;

use super::{Result, StreamerError, Streamer, conf, kind::{Family, Kind, Places}, process::command};
use crate::files;

/// Such a name asks for a monitor that is not there: `virtual:1920x1080@60`.
pub const VIRTUAL: &str = "virtual:";
/// The streamer does not know this key: its virtual monitor is the agent's.
const VIRTUAL_KEY: &str = "usbridge_virtual_display";
const LIST: Duration = Duration::from_secs(3);

/// A monitor the way the streamer sees it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// What it wants to be told to capture this one.
    pub pin: String,
    pub name: String,
    /// What the system calls the picture on it, or the plug it is in.
    pub output: String,
    pub size: (u32, u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outputs {
    Listed(Vec<Seen>),
    /// It uses the names the system has.
    AsTheSystem,
}

/// What the agent remembers about a virtual monitor for a Sunshine.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Virtual {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub spec: String,
    /// An older agent kept it here.
    #[serde(skip_serializing_if = "Option::is_none")]
    primary: Option<bool>,
    /// The card it was told to use for it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub linux_adapter: String,
}

impl Virtual {
    pub fn load(places: &Places) -> Self {
        fs::read(Self::path(places)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, places: &Places) -> io::Result<()> {
        files::replace(&Self::path(places), &serde_json::to_vec(self)?)
    }

    fn path(places: &Places) -> std::path::PathBuf {
        places.data(Family::Sunshine).join("usbridge_virtual_display.json")
    }
}

fn size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

/// `0  \\.\DISPLAY1  NVIDIA GeForce RTX 4070  0x10de  2560x1440`, or
/// `/dev/dri/card1  connectors: HDMI-A-1, DP-2`.
fn usbridge(text: &str) -> Vec<Seen> {
    let monitor = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [index, middle @ .., vendor, dimensions] = &words[..] else { return None };
        let index: u32 = index.parse().ok()?;
        vendor.strip_prefix("0x")?;
        let (output, card) = match middle {
            [output, card @ ..] if output.starts_with(r"\\.\") => (*output, card),
            card => ("", card),
        };
        Some(Seen { pin: index.to_string(), name: card.join(" "), output: output.into(), size: size(dimensions)? })
    };
    let plugs = |line: &str| {
        let (card, plugs) = line.split_once("connectors:")?;
        let card = card.trim().strip_prefix("/dev/dri/")?.to_owned();
        Some(plugs.split(',').map(str::trim).filter(|p| !p.is_empty()).map(move |plug| Seen { pin: format!("/dev/dri/{card}|{plug}"), name: plug.into(), output: format!("{card}-{plug}"), size: (0, 0) }).collect::<Vec<_>>())
    };
    text.lines().flat_map(|line| plugs(line).unwrap_or_else(|| monitor(line).into_iter().collect())).collect()
}

/// It writes what it finds into its log at each start.
fn sunshine_on_windows(log: &str) -> Vec<Seen> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Resolution {
        width: u32,
        height: u32,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Info {
        resolution: Resolution,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Device {
        device_id: String,
        display_name: String,
        friendly_name: String,
        info: Option<Info>,
    }
    let last = log.split("Currently available display devices:").skip(1).filter_map(|part| {
        serde_json::Deserializer::from_str(&part[part.find('[')?..]).into_iter::<Vec<Device>>().next()?.ok()
    }).last();
    last.into_iter().flatten().filter_map(|d| {
        let Resolution { width, height } = d.info?.resolution;
        let name = if d.friendly_name.is_empty() { d.display_name.clone() } else { d.friendly_name };
        // The agent's own virtual monitor is not one to pick.
        (width > 0 && height > 0 && !name.to_uppercase().contains("VDD")).then_some(Seen { pin: d.device_id, name, output: d.display_name, size: (width, height) })
    }).collect()
}

/// `Monitor 0 is DP-2:`
fn sunshine_on_linux(log: &str) -> Vec<Seen> {
    let mut found: Vec<Seen> = Vec::new();
    for line in log.lines() {
        let Some((number, name)) = line.split_once("Monitor ").and_then(|(_, rest)| rest.split_once(" is ")) else { continue };
        let (Ok(number), Some((name, _))) = (number.parse::<u32>(), name.split_once(':')) else { continue };
        found.retain(|s| s.output != name.trim());
        found.push(Seen { pin: number.to_string(), name: name.trim().into(), output: name.trim().into(), size: (0, 0) });
    }
    found
}

/// `  DP-1  2560x1440  +0+0  scale 1 DELL U2720Q  [primary]`
fn punktfunk(text: &str) -> Vec<Seen> {
    text.lines().filter_map(|line| {
        let line = line.strip_prefix("  ")?.trim();
        let (line, tags) = line.strip_suffix(']').and_then(|l| l.rsplit_once("  [")).unwrap_or((line, ""));
        if tags.contains("disabled") || tags.contains("virtual display") {
            return None;
        }
        let mut words = line.split_whitespace();
        let (output, size) = (words.next()?, size(words.next()?)?);
        let name = line.split_once("  scale ").map(|(_, rest)| rest.split_whitespace().skip(1).collect::<Vec<_>>().join(" "));
        Some(Seen { pin: output.into(), name: name.filter(|n| !n.is_empty()).unwrap_or_else(|| output.into()), output: output.into(), size })
    }).collect()
}

fn read(path: &Path) -> String {
    fs::read(path).map(|text| String::from_utf8_lossy(&text).into_owned()).unwrap_or_default()
}

/// Sunshine and Rubylight share the setting but not the names.
pub(super) fn translate(places: &Places, kind: Kind) -> io::Result<()> {
    let Some(path) = places.config(kind).filter(|_| cfg!(windows) && kind.family() == Family::Sunshine && Virtual::load(places).spec.is_empty()) else { return Ok(()) };
    let old = conf::get(&path, "output_name");
    let known = sunshine_on_windows(&read(&sunshines_log(places)));
    conf::set(&path, &[("output_name", in_the_words_of(kind, &old, &known))]).map(drop)
}

/// The virtual monitor comes only with a client, but the streamer is told
/// now what it will be called. Without one it is told to forget it.
pub(super) fn tell_of_virtual(places: &Places, kind: Kind, made: Option<Named>) -> io::Result<()> {
    let Some(config) = places.config(kind) else { return Ok(()) };
    let on_linux = cfg!(target_os = "linux");
    match (kind.family(), made) {
        (Family::Usbridge, Some(made)) if on_linux => conf::set(&config, &[("adapter_name", &made.card), ("kms_connector", &made.output)]),
        (Family::Usbridge, made) => conf::set(&config, &[("monitor_device", &made.unwrap_or_default().output)]),
        (_, Some(made)) if on_linux => {
            Virtual { linux_adapter: made.card.clone(), ..Virtual::load(places) }.save(places)?;
            conf::set(&config, &[("output_name", &made.output), ("adapter_name", &made.card)])
        }
        // It knows them by numbers, and this one has none yet. Without one it
        // captures the primary monitor, which the virtual one is there.
        (_, Some(_)) if cfg!(target_os = "macos") && kind == Kind::Sunshine => conf::set(&config, &[("output_name", "")]),
        // Rubylight does not know them by the name people see.
        (_, Some(made)) => conf::set(&config, &[("output_name", if kind == Kind::Rubylight { &made.output } else { &made.name })]),
        (_, None) => {
            let old = Virtual::load(places);
            if old.linux_adapter.is_empty() || !old.spec.is_empty() {
                return Ok(());
            }
            let ours = conf::get(&config, "adapter_name") == old.linux_adapter;
            Virtual { linux_adapter: String::new(), ..old }.save(places)?;
            if ours { conf::set(&config, &[("adapter_name", "")]) } else { Ok(false) }
        }
    }.map(drop)
}

/// Empty is the main monitor.
fn in_the_words_of<'a>(kind: Kind, pin: &'a str, known: &'a [Seen]) -> &'a str {
    let is_systems = pin.starts_with(r"\\.\DISPLAY");
    if pin.is_empty() || is_systems == (kind == Kind::Rubylight) {
        return pin;
    }
    let same = known.iter().find(|s| if is_systems { &s.output } else { &s.pin }.eq_ignore_ascii_case(pin));
    same.map_or("", |s| if is_systems { &s.pin } else { &s.output })
}

fn sunshines_log(places: &Places) -> std::path::PathBuf {
    places.data(Family::Sunshine).join("sunshine.log")
}

/// Where Punktfunk's choice is kept: it is told at each start.
fn punktfunks_pin(places: &Places) -> std::path::PathBuf {
    places.data(Family::Punktfunk).join("usbridge-capture-monitor")
}

pub(super) fn pin(places: &Places, kind: Kind) -> String {
    let config = places.config(kind).unwrap_or_default();
    let of = |key| conf::get(&config, key);
    match kind.family() {
        Family::Usbridge => match (of(VIRTUAL_KEY), of("kms_connector")) {
            (spec, _) if !spec.is_empty() => format!("{VIRTUAL}{spec}"),
            (_, plug) if cfg!(target_os = "linux") => if plug.is_empty() { plug } else { format!("{}|{plug}", of("adapter_name")) },
            _ => of("monitor_index"),
        },
        Family::Sunshine => match Virtual::load(places).spec {
            spec if spec.is_empty() => of("output_name"),
            spec => format!("{VIRTUAL}{spec}"),
        },
        Family::Punktfunk => read(&punktfunks_pin(places)).trim().to_owned(),
    }
}

/// Tells if it has to start anew to notice.
fn set_pin(places: &Places, kind: Kind, pin: &str) -> io::Result<bool> {
    let config = places.config(kind).unwrap_or_default();
    let spec = pin.strip_prefix(VIRTUAL);
    match kind.family() {
        Family::Usbridge => {
            let mut values = vec![(VIRTUAL_KEY, spec.unwrap_or_default()), ("virtual_display", "")];
            match (spec, pin.split_once('|')) {
                (Some(_), _) => {}
                (None, Some((card, plug))) => values.extend([("adapter_name", card), ("kms_connector", plug)]),
                (None, None) if pin.is_empty() => values.extend([("adapter_name", ""), ("kms_connector", ""), ("monitor_index", "")]),
                // A number means nothing on Linux.
                (None, None) if cfg!(target_os = "linux") => return Ok(false),
                (None, None) => values.push(("monitor_index", pin)),
            }
            conf::set(&config, &values)
        }
        Family::Sunshine => {
            let old = Virtual::load(places);
            let new = Virtual { spec: spec.unwrap_or_default().to_owned(), ..old.clone() };
            if new != old {
                new.save(places)?;
            }
            Ok((spec.is_none() && conf::set(&config, &[("output_name", pin)])?) || new != old)
        }
        Family::Punktfunk => {
            let path = punktfunks_pin(places);
            if read(&path).trim() == pin {
                return Ok(false);
            }
            files::replace(&path, pin.as_bytes()).map(|()| true)
        }
    }
}

impl Streamer {
    /// What an older agent, which asked for each streamer, was told.
    pub fn old_virtual_primary(&self) -> Option<bool> {
        match self.kind().family() {
            Family::Usbridge => Some(self.setting("virtual_display_primary").to_lowercase()).filter(|v| !v.is_empty()).map(|v| !matches!(v.as_str(), "false" | "0" | "no" | "off")),
            Family::Sunshine => Virtual::load(&self.places).primary,
            Family::Punktfunk => None,
        }
    }

    /// What it is told to capture. Empty is the main monitor.
    pub fn pin(&self) -> String {
        self.pin_of(self.kind())
    }

    pub fn pin_of(&self, kind: Kind) -> String {
        pin(&self.places, kind)
    }

    /// Tells if it has to start anew to notice.
    pub fn set_pin(&self, pin: &str) -> Result<bool> {
        self.set_pin_of(self.kind(), pin)
    }

    pub fn set_pin_of(&self, kind: Kind, pin: &str) -> Result<bool> {
        Ok(set_pin(&self.places, kind, pin.trim())?)
    }

    /// Which monitors it knows. Asking may start its program, but not while
    /// that is being replaced.
    pub async fn outputs(&self, kind: Kind) -> Result<Outputs> {
        let as_the_system = match kind.family() {
            Family::Sunshine => kind == Kind::Rubylight || cfg!(target_os = "macos"),
            Family::Usbridge => cfg!(target_os = "macos"),
            Family::Punktfunk => !cfg!(target_os = "linux"),
        };
        if as_the_system {
            return Ok(Outputs::AsTheSystem);
        }
        Ok(Outputs::Listed(match kind.family() {
            Family::Usbridge => usbridge(&self.ask(kind, "--list-capture-devices").await?),
            Family::Punktfunk => punktfunk(&self.ask(kind, "list-monitors").await?),
            Family::Sunshine => {
                let log = sunshines_log(&self.places);
                let parse = if cfg!(windows) { sunshine_on_windows } else { sunshine_on_linux };
                tokio::task::spawn_blocking(move || parse(&read(&log))).await.unwrap_or_default()
            }
        }))
    }

    async fn ask(&self, kind: Kind, question: &str) -> Result<String> {
        let _work = self.work.lock().await;
        let program = self.places.program(kind).ok_or(StreamerError::NotInstalled(kind.title()))?;
        let answer = command(&program).arg(question).current_dir(program.parent().unwrap_or(Path::new(""))).env("PUNKTFUNK_CONFIG_DIR", self.places.data(Family::Punktfunk)).output();
        let answer = tokio::time::timeout(LIST, answer).await.map_err(|_| StreamerError::Silent("it does not list the monitors".into()))??;
        Ok(String::from_utf8_lossy(&answer.stdout).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(pin: &str, name: &str, output: &str, size: (u32, u32)) -> Seen {
        Seen { pin: pin.into(), name: name.into(), output: output.into(), size }
    }

    #[test]
    fn reads_every_list() {
        let windows = "INDEX  DEVICE  ADAPTER  VENDOR  SIZE\n  0  \\\\.\\DISPLAY1  NVIDIA GeForce RTX 4070  0x10de  2560x1440\n  1  AMD Radeon  0x1002  1920x1080\n";
        assert_eq!(usbridge(windows), [seen("0", "NVIDIA GeForce RTX 4070", r"\\.\DISPLAY1", (2560, 1440)), seen("1", "AMD Radeon", "", (1920, 1080))]);
        assert_eq!(usbridge("KMS:\n  /dev/dri/card1       connectors: HDMI-A-1, DP-2\n"), [seen("/dev/dri/card1|HDMI-A-1", "HDMI-A-1", "card1-HDMI-A-1", (0, 0)), seen("/dev/dri/card1|DP-2", "DP-2", "card1-DP-2", (0, 0))]);

        let log = r#"[2026] Info: Currently available display devices:
[{"device_id":"{old}","display_name":"","friendly_name":"Old","info":null}]
[2026] Info: Currently available display devices:
[
  {"device_id":"{a-1}","display_name":"\\\\.\\DISPLAY1","friendly_name":"DELL [4K]","info":{"primary":true,"resolution":{"width":3840,"height":2160}}},
  {"device_id":"{v}","display_name":"\\\\.\\DISPLAY9","friendly_name":"VDD by MTT","info":{"resolution":{"width":1920,"height":1080}}},
  {"device_id":"{off}","display_name":"","friendly_name":"Off","info":null}
]
[2026] Info: more"#;
        let found = sunshine_on_windows(log);
        assert_eq!(found, [seen("{a-1}", "DELL [4K]", r"\\.\DISPLAY1", (3840, 2160))]);
        assert_eq!(in_the_words_of(Kind::Rubylight, "{A-1}", &found), r"\\.\DISPLAY1");
        assert_eq!(in_the_words_of(Kind::Sunshine, r"\\.\DISPLAY1", &found), "{a-1}");
        assert_eq!(in_the_words_of(Kind::Sunshine, r"\\.\DISPLAY7", &found), "");
        assert_eq!(in_the_words_of(Kind::Sunshine, "{gone}", &found), "{gone}");

        assert_eq!(sunshine_on_linux("Info: Monitor 1 is DP-2: x\nInfo: Monitor 0 is DP-2: x\nthe Monitor is off\n"), [seen("0", "DP-2", "DP-2", (0, 0))]);
        let list = "Monitors:\n  DP-1  2560x1440  +0+0  scale 1 DELL U2720Q  [primary]\n  DP-3  1920x1080  +0+0\n  DP-2  1920x1080  +0+0  scale 1  [disabled]\n";
        assert_eq!(punktfunk(list), [seen("DP-1", "DELL U2720Q", "DP-1", (2560, 1440)), seen("DP-3", "DP-3", "DP-3", (1920, 1080))]);
    }

    #[test]
    fn the_streamer_is_told_what_the_virtual_one_is_called() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().join("state"), program: folder.path().join("program"), settings: folder.path().into(), signalling: 0 };
        let made = || Some(Named { output: "Virtual-1".into(), name: "VDD by MTT".into(), card: "/dev/dri/card2".into() });
        let told = |kind, key| conf::get(&places.config(kind).unwrap(), key);
        set_pin(&places, Kind::Usbridge, "virtual:1920x1080@60").unwrap();
        tell_of_virtual(&places, Kind::Usbridge, made()).unwrap();
        assert_eq!(told(Kind::Usbridge, if cfg!(target_os = "linux") { "kms_connector" } else { "monitor_device" }), "Virtual-1");
        assert_eq!(pin(&places, Kind::Usbridge), "virtual:1920x1080@60");
        set_pin(&places, Kind::Sunshine, "virtual:1920x1080@60").unwrap();
        tell_of_virtual(&places, Kind::Sunshine, made()).unwrap();
        assert_eq!(told(Kind::Sunshine, "output_name"), if cfg!(target_os = "linux") { "Virtual-1" } else if cfg!(target_os = "macos") { "" } else { "VDD by MTT" });
        set_pin(&places, Kind::Sunshine, "").unwrap();
        tell_of_virtual(&places, Kind::Sunshine, None).unwrap();
        assert_eq!((told(Kind::Sunshine, "output_name"), told(Kind::Sunshine, "adapter_name")), (String::new(), String::new()));
    }

    #[test]
    fn a_choice_is_kept_and_taken_back() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().join("state"), program: folder.path().join("program"), settings: folder.path().into(), signalling: 0 };
        for kind in Kind::ALL {
            let real = if cfg!(target_os = "linux") { "/dev/dri/card1|DP-2" } else { "1" };
            for wanted in [real, "virtual:2560x1440@120", real, ""] {
                assert!(set_pin(&places, kind, wanted).unwrap(), "{kind:?} {wanted}");
                assert!(!set_pin(&places, kind, wanted).unwrap(), "{kind:?} {wanted}");
                assert_eq!(pin(&places, kind), wanted, "{kind:?}");
            }
        }
    }
}
