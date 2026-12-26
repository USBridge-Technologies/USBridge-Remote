//! The monitors clients can choose from: what the system, the graphics cards
//! and the streamer know of them, put together.

use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};

use serde::Serialize;
use tokio::time::sleep;
use usbridge_agent_host::screens::{Area, Monitor, Plug, ScreenError, Screens, made::Shape};

use crate::{Engine, engine::{EngineError, lock}, streamer::{kind::{Family, Kind}, outputs::{Outputs, Seen, VIRTUAL}}};

type Result<T, E = EngineError> = std::result::Result<T, E>;

/// How long the streamer's own list is good enough.
pub const FRESH: Duration = Duration::from_secs(2);
/// The same for the pointer, which only wants to know the place of a monitor.
const OLD: Duration = Duration::from_secs(60);
/// How long a monitor may take to come on.
const COMES_ON: Duration = Duration::from_secs(3);

const RATES: [u32; 6] = [30, 60, 120, 144, 165, 240];
const SIZES: [(u32, u32); 5] = [(3840, 2160), (2560, 1440), (1920, 1080), (1280, 720), (640, 480)];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps: Vec<u32>,
    pub pixel_format: &'static str,
}

impl Mode {
    pub fn new((width, height): (u32, u32), fps: &[u32]) -> Self {
        Self { width, height, fps: fps.to_vec(), pixel_format: "BGRA" }
    }
}

/// What a monitor can be streamed in: its own size first.
fn modes(own: (u32, u32)) -> Vec<Mode> {
    if own.0 == 0 || own.1 == 0 {
        return Vec::new();
    }
    let smaller = SIZES.into_iter().filter(|(w, h)| *w <= own.0 && *h <= own.1 && (*w, *h) != own);
    std::iter::once(own).chain(smaller).map(|size| Mode::new(size, &RATES)).collect()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Device {
    pub path: String,
    pub name: String,
    pub bus: &'static str,
    pub index: usize,
    pub connected: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub supported_modes: Vec<Mode>,
    /// Only for a virtual one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<bool>,
    /// Only if it can be switched on and off.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub monitor_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor_primary: Option<bool>,
    /// What the streamer has to be told to capture it, if it is known.
    #[serde(skip)]
    pub pin: Option<String>,
    #[serde(skip)]
    pub area: Option<Area>,
}

impl Device {
    /// Of a monitor the system knows.
    fn of(monitor: &Monitor, path: String, bus: &'static str) -> Self {
        let name = match (monitor.on, monitor.size) {
            (true, (0, 0)) => monitor.title(),
            (true, (width, height)) => format!("{} ({width}x{height})", monitor.title()),
            (false, _) => format!("{} (off)", monitor.title()),
        };
        Self { path, name, bus, connected: monitor.on, supported_modes: modes(monitor.size), area: monitor.on.then_some(monitor.area), ..Self::default() }.with(monitor)
    }

    /// The same for every streamer: the monitor, or the plug it is in.
    pub fn key(&self) -> &str {
        if self.monitor_id.is_empty() { &self.name } else { &self.monitor_id }
    }

    fn with(self, monitor: &Monitor) -> Self {
        Self { monitor_id: monitor.id.clone(), enabled: Some(monitor.on), monitor_primary: Some(monitor.primary), ..self }
    }
}

/// What a client calls it may be the streamer's name with a word before it.
fn without_kind(path: &str) -> &str {
    ["drm:", "winid:", "display:", "raw:"].iter().find_map(|kind| path.strip_prefix(kind)).unwrap_or(path)
}

fn on_windows(outputs: &Outputs, monitors: &[Monitor]) -> Vec<Device> {
    let real = || monitors.iter().filter(|m| !m.ours);
    let known = |seen: &Seen| monitors.iter().find(|m| m.on && !seen.output.is_empty() && m.output.eq_ignore_ascii_case(&seen.output));
    let path = |pin: &str| format!("winid:{pin}");
    let mut devices: Vec<Device> = match outputs {
        Outputs::Listed(seen) if !seen.is_empty() => seen.iter().filter(|s| !known(s).is_some_and(|m| m.ours)).map(|seen| {
            let device = match known(seen) {
                Some(monitor) => Device { supported_modes: modes(seen.size), ..Device::of(&Monitor { size: seen.size, ..monitor.clone() }, path(&seen.pin), "dxgi") },
                None => Device { path: path(&seen.pin), name: format!("{} ({}x{})", seen.name, seen.size.0, seen.size.1), bus: "dxgi", connected: true, supported_modes: modes(seen.size), ..Device::default() },
            };
            Device { pin: Some(seen.pin.clone()), ..device }
        }).collect(),
        Outputs::AsTheSystem => real().filter(|m| m.on).map(|m| Device { pin: Some(m.output.clone()), ..Device::of(m, path(&m.output), "dxgi") }).collect(),
        // It has not run yet, so nobody knows its names.
        Outputs::Listed(_) => Vec::new(),
    };
    let missing: Vec<_> = real().filter(|m| (!m.on || devices.is_empty()) && !devices.iter().any(|d| d.monitor_id == m.id)).map(|m| Device::of(m, format!("monitor:{}", m.id), "dxgi")).collect();
    devices.extend(missing);
    devices
}

/// The USBridge Streamer counts the monitors here, Sunshine has their ids.
fn on_macos(counts: bool, monitors: &[Monitor]) -> Vec<Device> {
    let on = monitors.iter().filter(|m| m.on).enumerate().filter(|(_, m)| !m.ours).map(|(n, m)| {
        Device { pin: Some(if counts { n.to_string() } else { m.id.clone() }), ..Device::of(m, format!("display:{n}"), "screen") }
    });
    on.chain(monitors.iter().filter(|m| !m.on).map(|m| Device::of(m, format!("monitor:{}", m.id), "screen"))).collect()
}

fn on_linux(outputs: &Outputs, monitors: &[Monitor], plugs: &[Plug]) -> Vec<Device> {
    let seen: &[Seen] = if let Outputs::Listed(seen) = outputs { seen } else { &[] };
    plugs.iter().enumerate().map(|(index, plug)| {
        // Without the card before it.
        let short = plug.name.split_once('-').filter(|(card, _)| card.starts_with("card")).map_or(plug.name.as_str(), |(_, name)| name);
        let pin = seen.iter().find(|s| s.output == plug.name || s.output == short).map(|s| s.pin.clone());
        let path = match &pin {
            _ if plug.from_x11 => format!("display:{index}"),
            None => format!("drm:{index}"),
            Some(pin) if pin.parse::<u32>().is_ok() => format!("drm:{pin}"),
            Some(pin) => format!("raw:{pin}"),
        };
        let device = Device {
            path,
            name: plug.name.clone(),
            bus: if plug.from_x11 { "x11" } else { "drm" },
            connected: true,
            supported_modes: plug.sizes.iter().map(|size| Mode::new(*size, &RATES)).collect(),
            pin,
            ..Device::default()
        };
        match monitors.iter().find(|m| m.id == short) {
            Some(monitor) => device.with(monitor),
            None => device,
        }
    }).collect()
}

/// The one a streamer told `pin` captures, and the main one when that is gone.
pub fn captured<'a>(devices: &'a [Device], pin: &str) -> Option<&'a Device> {
    devices.iter().find(|d| d.pin.as_deref() == Some(pin)).or_else(|| devices.iter().find(|d| d.monitor_primary == Some(true)))
}

/// The one to fall back to.
pub fn best(devices: &[Device]) -> Option<&Device> {
    let find = |fits: fn(&Device) -> bool| devices.iter().find(|d| fits(d));
    find(|d| d.monitor_primary == Some(true)).or_else(|| find(|d| d.connected)).or(devices.first())
}

/// What the streamer said when it was asked last.
type Asked = Option<(Instant, Kind, Arc<Outputs>)>;

pub struct Display {
    pub screens: Arc<Mutex<Box<dyn Screens>>>,
    pub(crate) asked: tokio::sync::Mutex<Asked>,
    streamed: Mutex<Option<Area>>,
    /// The virtual monitor clients can pick, before one does.
    pub offered: Mutex<Option<Shape>>,
}

impl Display {
    pub fn new(screens: Box<dyn Screens>) -> Self {
        Self { screens: Arc::new(Mutex::new(screens)), asked: tokio::sync::Mutex::default(), streamed: Mutex::default(), offered: Mutex::default() }
    }

    /// Systems may take their time over it.
    pub async fn ask<T: Send + 'static>(&self, work: impl FnOnce(&dyn Screens) -> T + Send + 'static) -> T {
        let screens = self.screens.clone();
        match tokio::task::spawn_blocking(move || work(&**lock(&screens))).await {
            Ok(answer) => answer,
            Err(gone) => std::panic::resume_unwind(gone.into_panic()),
        }
    }

    /// Where the streamed monitor is among the others, as last seen.
    pub fn streamed(&self) -> Option<Area> {
        *lock(&self.streamed)
    }
}

impl Engine {
    pub async fn monitors(&self) -> Vec<Device> {
        self.monitors_as_of(FRESH).await
    }

    async fn monitors_as_of(&self, age: Duration) -> Vec<Device> {
        let devices = self.monitors_for(self.streamer.kind(), age).await;
        let pin = self.streamer.pin();
        *lock(&self.display.streamed) = captured(&devices, &pin).and_then(|d| d.area);
        devices
    }

    /// As that streamer calls them, though another may be running.
    pub(crate) async fn monitors_for(&self, kind: Kind, age: Duration) -> Vec<Device> {
        let outputs = {
            let mut asked = self.display.asked.lock().await;
            match &*asked {
                Some((when, of, outputs)) if *of == kind && when.elapsed() < age => outputs.clone(),
                _ => {
                    let outputs = self.streamer.outputs(kind).await.unwrap_or_else(|error| {
                        tracing::debug!(target: "display", %error, "the streamer tells no monitors");
                        Outputs::Listed(Vec::new())
                    });
                    let outputs = Arc::new(outputs);
                    *asked = Some((Instant::now(), kind, outputs.clone()));
                    outputs
                }
            }
        };
        let (monitors, plugs) = self.display.ask(|screens| (screens.list().unwrap_or_default(), screens.plugs())).await;
        let mut devices = match () {
            () if cfg!(windows) => on_windows(&outputs, &monitors),
            () if cfg!(target_os = "macos") => on_macos(kind.family() == Family::Usbridge, &monitors),
            () => on_linux(&outputs, &monitors, &plugs),
        };
        for (index, device) in devices.iter_mut().enumerate() {
            device.index = index;
        }
        devices
    }

    /// Looks where the streamed monitor is now.
    pub(crate) async fn find_streamed(&self) {
        self.monitors_as_of(OLD).await;
    }

    /// Has the streamer capture something else. Empty is the main monitor.
    pub async fn stream(&self, pin: &str) -> Result<()> {
        let moved = self.streamer.set_pin(pin)?;
        let now = self.streamer.pin();
        if self.config().sunshine_output_name != now {
            self.change(|c| c.sunshine_output_name = now)?;
        }
        if moved && self.streamer.running() {
            self.restart_streamer().await?;
        }
        self.find_streamed().await;
        Ok(())
    }

    /// By the path a client got for it.
    pub async fn stream_device(&self, path: &str) -> Result<()> {
        let path = path.trim();
        if path.is_empty() || path.starts_with(VIRTUAL) {
            return self.stream(path).await;
        }
        let pin = match path.strip_prefix("monitor:") {
            Some(id) => self.pin_of_monitor(id).await?,
            None => self.monitors().await.into_iter().find(|d| d.path == path).and_then(|d| d.pin).unwrap_or_else(|| without_kind(path).to_owned()),
        };
        self.stream(&pin).await
    }

    /// Switches it on, and waits until the streamer has a name for it.
    async fn pin_of_monitor(&self, id: &str) -> Result<String> {
        let wanted = id.to_owned();
        self.display.ask(move |screens| screens.set_on(&wanted, true)).await?;
        let until = Instant::now() + COMES_ON;
        loop {
            let device = self.monitors_as_of(Duration::ZERO).await.into_iter().find(|d| d.monitor_id == id).ok_or(ScreenError::NotFound)?;
            if let Some(pin) = device.pin {
                return Ok(pin);
            }
            if device.enabled == Some(true) || Instant::now() > until {
                // Those that take an output's name take a monitor's, too.
                return Ok(device.name.rsplit_once(" (").map_or(device.name.as_str(), |(name, _)| name).to_owned());
            }
            sleep(Duration::from_millis(300)).await;
        }
    }

    pub async fn switch_monitor(&self, id: &str, on: bool) -> Result<()> {
        if id.starts_with(VIRTUAL) {
            return match (on, self.streamer.pin() == id) {
                (true, _) => self.stream(id).await,
                (false, true) => self.stream_real().await,
                (false, false) => Ok(()),
            };
        }
        let id = id.to_owned();
        Ok(self.display.ask(move |screens| screens.set_on(&id, on)).await?)
    }

    pub async fn make_primary(&self, id: &str) -> Result<()> {
        let id = id.to_owned();
        Ok(self.display.ask(move |screens| screens.make_primary(&id)).await?)
    }

    /// Goes back to a monitor somebody can look at.
    pub(crate) async fn stream_real(&self) -> Result<()> {
        let devices = self.monitors().await;
        let pin = best(&devices).and_then(|d| d.pin.clone()).unwrap_or_default();
        self.stream(&pin).await
    }

    /// The monitor or sound output chosen long ago may be gone. If there is
    /// only one other, that is meant now.
    pub(crate) async fn forget_what_is_gone(&self) -> Result<()> {
        let pin = self.streamer.pin();
        if !pin.is_empty() && !pin.starts_with(VIRTUAL) {
            let devices = self.monitors().await;
            let known: Vec<_> = devices.iter().filter_map(|d| d.pin.as_ref()).collect();
            // On Linux the streamer cannot start without its monitor.
            if !known.contains(&&pin) && (known.len() == 1 || (cfg!(target_os = "linux") && !known.is_empty())) {
                tracing::info!(target: "display", %pin, now = %known[0], "the chosen monitor is gone");
                self.stream(known[0]).await?;
            }
        }
        self.forget_missing_sound().await
    }
}

#[cfg(test)]
mod tests {
    use usbridge_agent_host::screens::Stage;

    use super::*;

    fn seen(pin: &str, output: &str) -> Seen {
        Seen { pin: pin.into(), name: "NVIDIA".into(), output: output.into(), size: (2560, 1440) }
    }

    fn paths(devices: &[Device]) -> Vec<(&str, &str)> {
        devices.iter().map(|d| (d.path.as_str(), d.name.as_str())).collect()
    }

    #[test]
    fn windows_and_the_streamer_agree_on_monitors() {
        let stage = Stage::with(&["DELL", "LG", "Beamer"]);
        {
            let mut all = stage.0.lock().unwrap();
            all[1].ours = true;
            all[2].on = false;
        }
        let monitors = stage.list().unwrap();
        let listed = on_windows(&Outputs::Listed(vec![seen("0", r"\\.\DISPLAY1"), seen("1", r"\\.\DISPLAY2"), seen("2", "")]), &monitors);
        assert_eq!(paths(&listed), [("winid:0", "DELL (2560x1440)"), ("winid:2", "NVIDIA (2560x1440)"), ("monitor:id-Beamer", "Beamer (off)")]);
        assert_eq!((listed[0].monitor_primary, listed[0].pin.as_deref(), listed[2].enabled, listed[2].connected), (Some(true), Some("0"), Some(false), false));
        assert_eq!(listed[0].supported_modes.iter().map(|m| m.width).collect::<Vec<_>>(), [2560, 1920, 1280, 640]);
        assert_eq!(paths(&on_windows(&Outputs::Listed(Vec::new()), &monitors)), [("monitor:id-DELL", "DELL (1920x1080)"), ("monitor:id-Beamer", "Beamer (off)")]);
        assert_eq!(paths(&on_windows(&Outputs::AsTheSystem, &monitors))[0], (r"winid:\\.\DISPLAY1", "DELL (1920x1080)"));
        assert_eq!(best(&listed).unwrap().path, "winid:0");

        let macs = on_macos(true, &monitors);
        assert_eq!((macs.len(), macs[0].path.as_str(), macs[0].pin.as_deref()), (2, "display:0", Some("0")));
        assert_eq!(on_macos(false, &monitors)[0].pin.as_deref(), Some("id-DELL"));
    }

    #[test]
    fn linux_has_plugs() {
        let plug = |name: &str, from_x11| Plug { name: name.into(), sizes: vec![(2560, 1440), (1920, 1080)], from_x11 };
        let plugs = [plug("card1-DP-2", false), plug("card1-HDMI-A-1", false)];
        let monitor = Monitor { id: "DP-2".into(), on: true, primary: true, ..Default::default() };
        let of = |seen| on_linux(&Outputs::Listed(seen), std::slice::from_ref(&monitor), &plugs);
        assert_eq!(of(vec![seen("/dev/dri/card1|DP-2", "card1-DP-2")])[0].path, "raw:/dev/dri/card1|DP-2");
        let sunshines = of(vec![seen("1", "DP-2"), seen("0", "HDMI-A-1")]);
        assert_eq!(paths(&sunshines), [("drm:1", "card1-DP-2"), ("drm:0", "card1-HDMI-A-1")]);
        assert_eq!((sunshines[0].monitor_id.as_str(), sunshines[1].enabled), ("DP-2", None));
        assert_eq!(of(Vec::new())[1].path, "drm:1");
        assert_eq!(on_linux(&Outputs::Listed(Vec::new()), &[], &[plug("DP-1", true)])[0].path, "display:0");
    }
}
