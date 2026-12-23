//! What the user, or the administrator, has to allow on this computer, and
//! what it does differently while somebody looks at it.

use std::{collections::BTreeMap, env, fs, io, path::PathBuf, time::Duration};

use usbridge_agent_admin::types::Gpu;
use usbridge_agent_host::{about, allowed, awake, firewall::{self, Ports, State}, kwin, launcher::{self, Streamer as Launched}, screens::driver, wifi};

use crate::{Engine, config::Config, engine::EngineError, files, streamer::{kind::{Kind, Places}, launch, outputs::Outputs}};

const TICK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub enum Permit {
    /// To move the mouse and press keys.
    Input,
    Screen,
    /// Streaming goes before other work.
    Priority,
    /// To read the screen from the graphics card.
    DirectCapture(Launched),
    VirtualMonitor,
    /// KDE shows everything as one picture, from the next login.
    OnePicture,
    /// To let clients through the firewall.
    Firewall(Ports),
}

/// Asks the system. It may ask the user, so all of it may take a while.
pub trait Permits: Send + Sync {
    /// `None` if there is nothing to allow, or nobody can tell.
    fn holds(&self, what: &Permit) -> Option<bool>;
    fn ask(&self, what: &Permit) -> io::Result<()>;
}

pub struct System;

impl Permits for System {
    fn holds(&self, what: &Permit) -> Option<bool> {
        match what {
            Permit::Input => Some(allowed::input()),
            Permit::Screen => Some(allowed::screen()),
            Permit::Priority => cfg!(target_os = "linux").then(launcher::has_priority),
            Permit::DirectCapture(streamer) => cfg!(target_os = "linux").then(|| launcher::is_ready(streamer)),
            Permit::VirtualMonitor => cfg!(not(target_os = "macos")).then(driver::is_ready),
            Permit::OnePicture => if cfg!(target_os = "linux") { kwin::is_single_plane() } else { None },
            Permit::Firewall(ports) => match firewall::state(ports) {
                State::Open => Some(true),
                State::Closed(_) => Some(false),
                State::None | State::Unknown => None,
            },
        }
    }

    fn ask(&self, what: &Permit) -> io::Result<()> {
        match what {
            Permit::Input => allowed::ask_for_input(),
            Permit::Screen => allowed::ask_for_screen(),
            Permit::Priority => {
                let own = dirs::home_dir().unwrap_or_default().join(".config/usbridge-agent/punktfunk/punktfunk-host");
                launcher::give_priority(&[own].into_iter().filter(|p| p.is_file()).collect::<Vec<_>>())
            }
            Permit::DirectCapture(streamer) => launcher::allow(streamer),
            Permit::VirtualMonitor => driver::install(),
            Permit::OnePicture => kwin::make_single_plane(),
            Permit::Firewall(ports) => firewall::open(ports),
        }
    }
}

/// Everything is allowed as soon as somebody asks, for tests.
#[derive(Default)]
pub struct Granted(pub std::sync::Mutex<Vec<Permit>>);

impl Permits for Granted {
    fn holds(&self, what: &Permit) -> Option<bool> {
        Some(crate::engine::lock(&self.0).contains(what))
    }

    fn ask(&self, what: &Permit) -> io::Result<()> {
        crate::engine::lock(&self.0).push(what.clone());
        Ok(())
    }
}

/// All a client may want to reach.
fn ports(config: &Config, places: &Places) -> Ports {
    let base = config.sunshine_port.saturating_sub(1);
    let mut tcp = vec![config.http_port, config.usb_passthrough_port, places.signalling, base.saturating_sub(5), base, base.saturating_add(21)];
    tcp.extend(config.https().then_some(config.tls_port));
    Ports { tcp, udp: (9..=13).map(|n| base.saturating_add(n)).collect() }
}

fn vendor(card: &str) -> &'static str {
    let card = card.to_lowercase();
    let of = [("nvidia", &["nvidia", "geforce", "quadro", "tesla"][..]), ("amd", &["amd", "radeon"]), ("intel", &["intel", "arc(tm)"])];
    of.into_iter().find(|(_, names)| names.iter().any(|n| card.contains(n))).map_or("", |(vendor, _)| vendor)
}

/// How the launcher can start it, if it can.
pub fn launched(kind: Kind, places: &Places) -> Option<Launched> {
    let tree = |name| Launched::Tree { name, program: places.downloaded_program(kind), release: places.downloaded(kind).with_added_extension("release") };
    match kind {
        Kind::Usbridge => Some(Launched::Usbridge { release: places.downloaded(kind).join("release") }),
        Kind::Sunshine => Some(tree("sunshine")),
        Kind::Vibepollo => Some(tree("vibepollo")),
        Kind::Rubylight | Kind::Punktfunk => None,
    }
}

impl Engine {
    async fn on_system<T: Send + 'static>(&self, work: impl FnOnce(&dyn Permits) -> T + Send + 'static) -> io::Result<T> {
        let permits = self.permits.clone();
        tokio::task::spawn_blocking(move || work(&*permits)).await.map_err(io::Error::other)
    }

    pub async fn holds(&self, what: Permit) -> Option<bool> {
        if let Permit::Firewall(ports) = &what && self.opened(ports) {
            return Some(true);
        }
        self.on_system(move |p| p.holds(&what)).await.ok().flatten()
    }

    /// The ports opened last. Later only the administrator could see it.
    fn opened_file(&self) -> PathBuf {
        self.config().state_dir.join("firewall-ports.json")
    }

    fn opened(&self, ports: &Ports) -> bool {
        let known: BTreeMap<String, Vec<u16>> = fs::read(self.opened_file()).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        let has = |protocol: &str, wanted: &[u16]| known.get(protocol).is_some_and(|open| wanted.iter().all(|p| open.contains(p)));
        has("tcp", &ports.tcp) && has("udp", &ports.udp)
    }

    /// Waits for the user, and tells if it is allowed now.
    pub async fn ask_for(&self, what: Permit) -> Result<bool, EngineError> {
        let asked = what.clone();
        self.on_system(move |p| p.ask(&asked)).await?.map_err(EngineError::NotAllowed)?;
        match &what {
            Permit::Firewall(ports) => files::replace(&self.opened_file(), &serde_json::to_vec(&BTreeMap::from([("tcp", &ports.tcp), ("udp", &ports.udp)])).expect("plain data"))?,
            // The new monitor comes on by itself, and nobody sees it.
            Permit::VirtualMonitor if !self.streamer.in_session() => drop(self.display.ask(|screens| screens.undo(<_>::default())).await),
            Permit::Priority | Permit::DirectCapture(_) if self.streamer.running() => self.restart_streamer().await?,
            _ => {}
        }
        Ok(self.holds(what).await.unwrap_or(true))
    }

    /// By what the window calls it.
    pub fn permit(&self, name: &str) -> Option<Permit> {
        Some(match name {
            "accessibility" => Permit::Input,
            "screen-recording" => Permit::Screen,
            "priority" => Permit::Priority,
            "direct-capture" => Permit::DirectCapture(launched(self.streamer.kind(), &self.streamer.places)?),
            "virtual-display" => Permit::VirtualMonitor,
            "one-picture" => Permit::OnePicture,
            "firewall" => Permit::Firewall(ports(&self.config(), &self.streamer.places)),
            _ => return None,
        })
    }

    /// Only if the streamer is to read the graphics card.
    pub async fn captures_directly(&self) -> bool {
        let kind = self.streamer.kind();
        let Some(permit) = self.permit("direct-capture").filter(|_| launch::captures_directly(kind, &self.config())) else { return true };
        self.holds(permit).await.unwrap_or(false)
    }

    pub async fn gpus(&self) -> Vec<Gpu> {
        let names = tokio::task::spawn_blocking(about::graphics).await.unwrap_or_default();
        let mut gpus: Vec<Gpu> = names.into_iter().map(|name| Gpu { vendor: vendor(&name).into(), name, ..Gpu::default() }).collect();
        let monitors = self.monitors().await;
        let seen = self.display.asked.lock().await.as_ref().map(|(_, kind, outputs)| (*kind, outputs.clone()));
        let pin = self.streamer.pin();
        for monitor in monitors.iter().filter(|m| m.bus != "virtual") {
            // Only our own streamer on Windows says which card it is on.
            let card = seen.as_ref().and_then(|(kind, outputs)| match &**outputs {
                Outputs::Listed(all) if cfg!(windows) && *kind == Kind::Usbridge => all.iter().find(|s| Some(&s.pin) == monitor.pin.as_ref()).map(|s| s.name.as_str()),
                _ => None,
            });
            let one = gpus.len() == 1;
            if let Some(gpu) = gpus.iter_mut().find(|g| one || Some(g.name.as_str()) == card) {
                gpu.monitors.push(monitor.name.clone());
                gpu.streaming |= self.streamer.running() && monitor.pin.as_ref() == Some(&pin);
            }
        }
        gpus
    }

    /// Asks for the right first, which only the administrator can give.
    pub async fn keep_wifi_quiet(&self, on: bool) -> Result<(), EngineError> {
        if on {
            tokio::task::spawn_blocking(wifi::allow).await.map_err(io::Error::other)?.map_err(EngineError::NotAllowed)?;
        }
        self.change(|c| c.disable_awdl_during_streaming = on).map(drop)
    }

    pub(crate) async fn look_after_wifi(&self) {
        if !wifi::IS_THERE {
            return std::future::pending().await;
        }
        let mut quiet = false;
        let mut tick = tokio::time::interval(TICK);
        loop {
            tick.tick().await;
            let wanted = self.config().disable_awdl_during_streaming && self.streamer.in_session();
            if wanted || quiet {
                let done = tokio::task::spawn_blocking(move || wifi::switch(wanted)).await.map_err(io::Error::other).flatten();
                if let Err(error) = done && wanted != quiet {
                    tracing::warn!(target: "engine", %error, wanted, "the network of AirDrop does not listen");
                }
            }
            quiet = wanted;
        }
    }

    /// For the end of the engine.
    pub(crate) fn wifi_as_before(&self) {
        if wifi::IS_THERE && self.config().disable_awdl_during_streaming {
            let _ = wifi::switch(false);
        }
    }

    /// The copy of a new streamer that may read the graphics card needs no
    /// password, but has to be made before it starts.
    pub(crate) fn refresh_launcher(kind: Kind, places: &Places) {
        if let Some(streamer) = launched(kind, places)
            && let Err(error) = launcher::refresh(&streamer)
        {
            tracing::warn!(target: "streamer", %error, "the older copy of it reads the screen");
        }
    }
}

/// For the program that runs the engine, not for tests: it changes the
/// computer.
pub fn settle() {
    awake::stay();
    std::thread::spawn(driver::refresh);
}

/// How this desktop is best captured. A login screen has no desktop at all.
pub fn best_capture() -> &'static str {
    let has = |name: &str| env::var_os(name).is_some_and(|v| !v.is_empty());
    if !has("WAYLAND_DISPLAY") && has("DISPLAY") { "x11" } else { "kms" }
}

pub fn is_kde() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains("KDE")) || env::var("KDE_FULL_SESSION").is_ok_and(|v| v == "true")
}

/// KWin lets a program with the right file beside it watch, without asking.
pub fn is_kde_on_wayland() -> bool {
    is_kde() && env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Desk, tests::engine_with};

    #[tokio::test]
    async fn what_is_opened_once_stays_open() {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine_with(folder.path(), Desk::none());
        let firewall = || engine.permit("firewall").unwrap();
        assert_eq!(engine.holds(firewall()).await, Some(false));
        assert!(engine.ask_for(firewall()).await.unwrap());
        assert!(engine.opened_file().is_file());
        // Another port is another question.
        engine.change(|c| c.sunshine_port = 50000).unwrap();
        assert_eq!(engine.holds(firewall()).await, Some(false));
        assert_eq!(engine.permit("everything"), None);
    }

    #[test]
    fn clients_need_these_ports() {
        let config = Config { http_port: 8080, tls_port: 8443, usb_passthrough_port: 7575, sunshine_port: 47990, ..Config::default() };
        let mut all = ports(&config, &Places::new("state".as_ref()));
        all.tcp.sort_unstable();
        assert_eq!(all.tcp, [7575, 8080, 8443, 8444, 47984, 47989, 48010]);
        assert_eq!(all.udp, [47998, 47999, 48000, 48001, 48002]);
    }

    #[test]
    fn knows_who_made_a_card() {
        let of = ["NVIDIA GeForce RTX 4070", "Radeon RX 7800 XT", "Intel(R) UHD Graphics 770", "Apple M4"].map(vendor);
        assert_eq!(of, ["nvidia", "amd", "intel", ""]);
    }
}
