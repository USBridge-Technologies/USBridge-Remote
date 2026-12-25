//! GNOME: Mutter arranges its monitors through a call on the bus. It takes
//! only a whole arrangement, in which they touch and one is the primary.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use zbus::{blocking::Connection, zvariant::{OwnedValue, Type, Value}};

use super::{Result, ScreenError, desktop::{Change, Mode, Output, Place, Size}};

const NAME: &str = "org.gnome.Mutter.DisplayConfig";
const PATH: &str = "/org/gnome/Mutter/DisplayConfig";
/// Until the user logs out, without asking them whether to keep it.
const TEMPORARY: u32 = 1;
/// Places are in units of the desktop, not in pixels.
const LOGICAL: u32 = 1;

type About = HashMap<String, OwnedValue>;

#[derive(Debug, Clone, Deserialize, Serialize, Type)]
struct Spec {
    connector: String,
    vendor: String,
    product: String,
    serial: String,
}

#[derive(Debug, Deserialize, Serialize, Type)]
struct ItsMode {
    id: String,
    width: i32,
    height: i32,
    refresh: f64,
    preferred_scale: f64,
    scales: Vec<f64>,
    about: About,
}

#[derive(Debug, Deserialize, Serialize, Type)]
struct Monitor {
    spec: Spec,
    modes: Vec<ItsMode>,
    about: About,
}

#[derive(Debug, Deserialize, Serialize, Type)]
struct Shown {
    x: i32,
    y: i32,
    scale: f64,
    transform: u32,
    primary: bool,
    monitors: Vec<Spec>,
    about: About,
}

#[derive(Debug, Deserialize, Serialize, Type)]
struct State {
    serial: u32,
    monitors: Vec<Monitor>,
    shown: Vec<Shown>,
    about: About,
}

/// One place of the arrangement, with the monitors that show it.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
struct Wanted {
    x: i32,
    y: i32,
    scale: f64,
    transform: u32,
    primary: bool,
    /// The plug, and the name of a mode.
    monitors: Vec<(String, String, HashMap<String, Value<'static>>)>,
}

fn is(about: &About, what: &str) -> bool {
    about.get(what).is_some_and(|v| bool::try_from(v).unwrap_or(false))
}

fn bus() -> Result<Connection> {
    Connection::session().map_err(|_| ScreenError::Unsupported)
}

pub fn is_here() -> bool {
    bus().is_ok_and(|bus| {
        let answer = bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &NAME);
        answer.is_ok_and(|a| a.body().deserialize().unwrap_or(false))
    })
}

fn ask(bus: &Connection) -> Result<State> {
    let failed = |e: zbus::Error| ScreenError::from("GNOME does not tell of its monitors", e);
    bus.call_method(Some(NAME), PATH, Some(NAME), "GetCurrentState", &()).and_then(|a| a.body().deserialize()).map_err(failed)
}

impl Monitor {
    fn now(&self) -> Option<&ItsMode> {
        self.modes.iter().find(|m| is(&m.about, "is-current"))
    }

    fn best(&self) -> Option<&ItsMode> {
        self.modes.iter().find(|m| is(&m.about, "is-preferred")).or_else(|| self.modes.first())
    }
}

impl State {
    fn monitor(&self, name: &str) -> Result<&Monitor> {
        self.monitors.iter().find(|m| m.spec.connector == name).ok_or(ScreenError::NotFound)
    }

    fn outputs(&self) -> Vec<Output> {
        self.monitors.iter().enumerate().map(|(n, monitor)| {
            let name = &monitor.spec.connector;
            let shown = self.shown.iter().find(|s| s.monitors.iter().any(|m| m.connector == *name));
            let size = |m: &ItsMode| Size { width: m.width, height: m.height };
            Output {
                id: n as u32,
                name: name.clone(),
                enabled: shown.is_some(),
                connected: true,
                priority: shown.is_some_and(|s| s.primary).into(),
                size: monitor.now().filter(|_| shown.is_some()).map(size).unwrap_or_default(),
                pos: shown.map(|s| Place { x: s.x, y: s.y }).unwrap_or_default(),
                modes: monitor.modes.iter().map(|m| Mode { id: m.id.clone(), refresh: m.refresh, size: size(m) }).collect(),
            }
        }).collect()
    }

    fn layout_mode(&self) -> Option<u32> {
        self.about.get("layout-mode").and_then(|v| u32::try_from(v).ok())
    }

    /// How wide it is in the arrangement.
    fn width(&self, wanted: &Wanted) -> i32 {
        let mode = wanted.monitors.first().and_then(|(name, id, _)| self.monitor(name).ok()?.modes.iter().find(|m| m.id == *id));
        let (width, height) = mode.map_or((0, 0), |m| (m.width, m.height));
        let across = if wanted.transform % 2 == 1 { height } else { width };
        if self.layout_mode() == Some(LOGICAL) { (f64::from(across) / wanted.scale).round() as i32 } else { across }
    }

    fn arrange(&self, changes: &[Change]) -> Result<Vec<Wanted>> {
        let mut all: Vec<Wanted> = self.shown.iter().map(|s| {
            let monitors = s.monitors.iter().filter_map(|spec| Some((spec.connector.clone(), self.monitor(&spec.connector).ok()?.now()?.id.clone(), HashMap::new()))).collect();
            Wanted { x: s.x, y: s.y, scale: s.scale, transform: s.transform, primary: s.primary, monitors }
        }).collect();
        let shows = |wanted: &Wanted, name: &str| wanted.monitors.iter().any(|m| m.0 == *name);
        let mut moved = false;
        for change in changes {
            match change {
                Change::On(name) => {
                    let best = self.monitor(name)?.best().ok_or(ScreenError::NotFound)?;
                    if !all.iter().any(|w| shows(w, name)) {
                        // Behind all others until they are put in a row.
                        all.push(Wanted { x: i32::MAX, y: 0, scale: best.preferred_scale, transform: 0, primary: false, monitors: vec![(name.clone(), best.id.clone(), HashMap::new())] });
                        moved = true;
                    }
                }
                Change::Off(name) => {
                    all.iter_mut().for_each(|w| w.monitors.retain(|m| m.0 != *name));
                    all.retain(|w| !w.monitors.is_empty());
                    moved = true;
                }
                Change::Primary(name) => {
                    if !all.iter().any(|w| shows(w, name)) {
                        return Err(ScreenError::NotFound);
                    }
                    all.iter_mut().for_each(|w| w.primary = shows(w, name));
                }
                Change::Mode(name, id) => {
                    let mode = self.monitor(name)?.modes.iter().find(|m| m.id == *id).ok_or(ScreenError::NotFound)?;
                    let wanted = all.iter_mut().find(|w| shows(w, name)).ok_or(ScreenError::NotFound)?;
                    wanted.monitors.iter_mut().filter(|m| m.0 == *name).for_each(|m| m.1.clone_from(id));
                    if !mode.scales.iter().any(|s| (s - wanted.scale).abs() < 0.01) {
                        wanted.scale = mode.preferred_scale;
                    }
                    moved = true;
                }
            }
        }
        if all.is_empty() {
            return Err(ScreenError::LastOne);
        }
        if moved {
            // In a row, as they may neither overlap nor leave a gap.
            all.sort_by_key(|w| (w.x, w.y));
            let mut x = 0;
            for wanted in &mut all {
                (wanted.x, wanted.y) = (x, 0);
                x += self.width(wanted);
            }
        }
        if !all.iter().any(|w| w.primary) {
            all[0].primary = true;
        }
        Ok(all)
    }
}

pub fn outputs() -> Result<Vec<Output>> {
    Ok(ask(&bus()?)?.outputs())
}

pub fn change(changes: &[Change]) -> Result<()> {
    let bus = bus()?;
    let state = ask(&bus)?;
    let wanted = state.arrange(changes)?;
    let about: HashMap<&str, Value> = state.layout_mode().filter(|_| is(&state.about, "supports-changing-layout-mode")).map(|mode| ("layout-mode", Value::from(mode))).into_iter().collect();
    let answer = bus.call_method(Some(NAME), PATH, Some(NAME), "ApplyMonitorsConfig", &(state.serial, TEMPORARY, wanted, about));
    answer.map(drop).map_err(|e| ScreenError::from("GNOME did not take the change", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn about(what: &[&str]) -> About {
        what.iter().map(|name| ((*name).to_owned(), OwnedValue::from(true))).collect()
    }

    fn monitor(name: &str, on: bool) -> Monitor {
        let mode = |id: &str, width, height, scale, what: &[&str]| ItsMode { id: id.into(), width, height, refresh: 60.0, preferred_scale: scale, scales: vec![1.0, scale], about: about(what) };
        let spec = Spec { connector: name.into(), vendor: "V".into(), product: "P".into(), serial: "S".into() };
        Monitor { spec, modes: vec![mode("4k", 3840, 2160, 2.0, if on { &["is-current", "is-preferred"] } else { &["is-preferred"] }), mode("hd", 1920, 1080, 1.0, &[])], about: About::new() }
    }

    fn state() -> State {
        let monitors = vec![monitor("DP-1", true), monitor("DP-2", true), monitor("Virtual-1", false)];
        let shown = |n: usize, x, primary| Shown { x, y: 0, scale: 2.0, transform: 0, primary, monitors: vec![monitors[n].spec.clone()], about: About::new() };
        let shown = vec![shown(0, 0, true), shown(1, 1920, false)];
        State { serial: 1, monitors, shown, about: [("layout-mode".to_owned(), OwnedValue::from(LOGICAL))].into() }
    }

    fn places(wanted: &[Wanted]) -> Vec<(&str, &str, i32, bool)> {
        wanted.iter().map(|w| (w.monitors[0].0.as_str(), w.monitors[0].1.as_str(), w.x, w.primary)).collect()
    }

    /// As Mutter's own description of the calls has them.
    #[test]
    fn the_calls_have_the_right_shape() {
        assert_eq!(State::SIGNATURE.to_string(), "(ua((ssss)a(siiddada{sv})a{sv})a(iiduba(ssss)a{sv})a{sv})");
        assert_eq!(<(u32, u32, Vec<Wanted>, HashMap<&str, Value>)>::SIGNATURE.to_string(), "(uua(iiduba(ssa{sv}))a{sv})");
    }

    #[test]
    fn tells_what_is_plugged_in() {
        let all = state().outputs();
        assert_eq!(all.iter().map(|o| (o.name.as_str(), o.enabled, o.priority, o.pos.x, o.size.width)).collect::<Vec<_>>(), [("DP-1", true, 1, 0, 3840), ("DP-2", true, 0, 1920, 3840), ("Virtual-1", false, 0, 0, 0)]);
    }

    #[test]
    fn monitors_touch_and_one_is_the_primary() {
        let arrange = |changes: &[Change]| state().arrange(changes).unwrap();
        assert_eq!(places(&arrange(&[Change::On("Virtual-1".into()), Change::Primary("Virtual-1".into())])), [("DP-1", "4k", 0, false), ("DP-2", "4k", 1920, false), ("Virtual-1", "4k", 3840, true)]);
        assert_eq!(places(&arrange(&[Change::Off("DP-1".into())])), [("DP-2", "4k", 0, true)]);
        assert_eq!(places(&arrange(&[Change::Mode("DP-1".into(), "hd".into())])), [("DP-1", "hd", 0, true), ("DP-2", "4k", 1920, false)]);
        assert_eq!(state().arrange(&[Change::Off("DP-1".into()), Change::Off("DP-2".into())]), Err(ScreenError::LastOne));
        assert_eq!(state().arrange(&[Change::Primary("Virtual-1".into())]), Err(ScreenError::NotFound), "it is off");
    }
}
