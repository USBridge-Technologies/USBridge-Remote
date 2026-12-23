//! USB devices of clients, plugged into this computer. The work is done by a
//! program of its own, the broker. It is not open source, so it runs only
//! after the owner agreed to it.

mod bridge;
pub(crate) mod browser;

use std::{fs, io, net::{Ipv4Addr, SocketAddr}, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{io::{AsyncBufReadExt, AsyncWriteExt, BufReader}, net::{TcpSocket, TcpStream}, sync::Notify, time::{Instant, sleep, timeout}};
use usbridge_agent_admin::types::{Dongle, Usb as Shown};
use usbridge_agent_host::usbip;

use crate::{Engine, config::{Config, apart}, download, engine::{EngineError, lock}, files, hwid, streamer::process::{Plan, Process}, supply::SupplyError};

pub(crate) use bridge::Bridge;

/// The streamer finds the broker here.
pub fn control() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, if apart().is_some() { 18190 } else { 18090 }).into()
}

const LOOK: Duration = Duration::from_secs(15);
const AGAIN: Duration = Duration::from_secs(5 * 60);
const UPDATE: Duration = Duration::from_secs(60 * 60);
const DIAL: Duration = Duration::from_millis(800);
const ANSWER: Duration = Duration::from_secs(5);
/// How many ports after the wanted one are tried.
const OTHER_PORTS: u16 = 20;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TextMode {
    /// Text is typed key by key.
    #[default]
    Keys,
    Clipboard,
}

impl TextMode {
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Keys, Self::Clipboard].into_iter().find(|m| m.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Clipboard => "clipboard",
        }
    }
}

/// With another one of these the broker has to start anew.
#[derive(Debug, Clone, PartialEq)]
struct Setup {
    secret: String,
    port: u16,
    licensed: bool,
}

#[derive(Default)]
struct Running {
    process: Option<(Process, Setup)>,
}

#[derive(Default)]
struct State {
    port: u16,
    trouble: String,
    text: TextMode,
}

pub struct Usb {
    control: SocketAddr,
    running: tokio::sync::Mutex<Running>,
    state: Mutex<State>,
    wake: Notify,
    pub(crate) bridge: Bridge<usbridge_tailnet::Node>,
    pub(crate) browser: browser::Devices,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    ok: bool,
    error: Value,
    stub_driver: bool,
    vhci_driver: bool,
    sessions: Option<Vec<String>>,
    dongle: Option<Dongle>,
}

fn file_name() -> String {
    format!("usbridge-usb-broker{}", std::env::consts::EXE_SUFFIX)
}

fn folder(state: &Path) -> PathBuf {
    state.join("usb-broker")
}

/// What was downloaded, or what came with the agent.
fn find(state: &Path) -> Option<PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    let places = [Some(folder(state)), beside.as_ref().map(|b| b.join("usb-broker")), beside];
    places.into_iter().flatten().map(|p| p.join(file_name())).find(|p| p.is_file())
}

/// Not by listening: a firewall may ask the user about that.
fn hold(port: u16) -> io::Result<TcpSocket> {
    let socket = TcpSocket::new_v4()?;
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind((Ipv4Addr::UNSPECIFIED, port).into())?;
    Ok(socket)
}

/// The wanted port or one of the next.
fn free_port(wanted: u16) -> u16 {
    (wanted..=wanted.saturating_add(OTHER_PORTS)).find(|port| hold(*port).is_ok()).unwrap_or(wanted)
}

/// The last thing a program wrote, without colours.
fn last_line(log: &Path) -> Option<String> {
    let text = String::from_utf8_lossy(&fs::read(log).ok()?).into_owned();
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
    let mut parts = line.split("\x1b[");
    let first = parts.next().unwrap_or_default().to_owned();
    Some(parts.fold(first, |text, part| text + part.split_once('m').map_or(part, |(_, rest)| rest)).trim().to_owned())
}

impl Usb {
    pub fn new(control: SocketAddr) -> Self {
        Self { control, running: tokio::sync::Mutex::default(), state: Mutex::default(), wake: Notify::new(), bridge: Bridge::default(), browser: browser::Devices::default() }
    }

    /// The settings have changed.
    pub fn look_again(&self) {
        self.wake.notify_one();
    }

    /// Where the broker takes devices.
    pub fn port(&self, config: &Config) -> u16 {
        match lock(&self.state).port {
            0 => config.usb_passthrough_port,
            port => port,
        }
    }

    pub fn text_mode(&self) -> TextMode {
        lock(&self.state).text
    }

    async fn ask(&self, question: Value) -> io::Result<Answer> {
        let mut stream = timeout(DIAL, TcpStream::connect(self.control)).await??;
        let mut line = String::new();
        timeout(ANSWER, async {
            stream.write_all(format!("{question}\n").as_bytes()).await?;
            BufReader::new(&mut stream).read_line(&mut line).await
        })
        .await??;
        Ok(serde_json::from_str(&line)?)
    }

    async fn tell_text_mode(&self, mode: TextMode) -> io::Result<()> {
        let answer = self.ask(json!({ "cmd": "text_mode", "mode": mode.name() })).await?;
        if answer.ok { Ok(()) } else { Err(io::Error::other(format!("the USB broker refuses: {}", answer.error.as_str().unwrap_or("no reason given")))) }
    }

    /// Kept for a broker that starts later.
    pub async fn set_text_mode(&self, mode: TextMode) -> io::Result<()> {
        lock(&self.state).text = mode;
        self.tell_text_mode(mode).await
    }

    pub async fn stop(&self) {
        if let Some((process, _)) = self.running.lock().await.process.take() {
            process.stop().await;
        }
    }
}

impl Engine {
    pub async fn usb_state(&self) -> Shown {
        let config = self.config();
        let (has_driver, may_attach) = tokio::task::spawn_blocking(|| (usbip::has_driver(), usbip::may_attach())).await.unwrap_or_default();
        let mut shown = Shown {
            available: usbip::IS_POSSIBLE,
            vhci_driver: has_driver,
            attach_granted: may_attach,
            consent_given: config.usb_broker_consent == Some(true),
            configured_port: config.usb_passthrough_port,
            listen_port: self.usb.port(&config),
            ..Shown::default()
        };
        match self.usb.ask(json!({ "cmd": "status" })).await {
            Ok(answer) => {
                shown.broker_alive = true;
                shown.stub_driver = answer.stub_driver;
                shown.vhci_driver |= cfg!(windows) && answer.vhci_driver;
                shown.sessions = answer.sessions.unwrap_or_default();
                if answer.dongle.as_ref().is_some_and(|d| d.error.is_empty()) {
                    (shown.available, shown.vhci_driver) = (true, true);
                }
                shown.dongle = answer.dongle;
            }
            Err(_) if find(&config.state_dir).is_none() => shown.broker_error = "it is not downloaded yet".into(),
            Err(error) => shown.broker_error = error.to_string(),
        }
        if !shown.broker_alive {
            shown.broker_last_exit = lock(&self.usb.state).trouble.clone();
        }
        if !shown.vhci_driver {
            shown.driver_hint = if usbip::IS_POSSIBLE { "It lets this computer take USB devices of clients" } else { "Plug in the USBridge dongle: this system has no USB/IP driver" }.into();
        }
        shown
    }

    /// The owner agrees to run the broker.
    pub fn enable_usb(&self) -> Result<(), EngineError> {
        self.change(|c| c.usb_broker_consent = Some(true))?;
        self.usb.look_again();
        Ok(())
    }

    pub async fn install_usb_driver(&self) -> io::Result<()> {
        let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("usbip-win")));
        let folders: Vec<_> = [Some(folder(&self.config().state_dir).join("usbip-win")), beside].into_iter().flatten().collect();
        tokio::task::spawn_blocking(move || usbip::install_driver(&folders)).await.map_err(io::Error::other)?
    }

    pub(crate) async fn look_after_usb(self: Arc<Self>) {
        let bridge = self.usb.bridge.open().await.inspect_err(|error| tracing::warn!(target: "usb", %error, "devices do not come through Tailscale")).ok();
        let mut due = Instant::now();
        loop {
            let config = self.config();
            if config.usb_broker_consent == Some(true) {
                if Instant::now() >= due {
                    due = Instant::now() + match self.bring_broker(&config).await {
                        Ok(()) => UPDATE,
                        // It may come any moment.
                        Err(SupplyError::NoLicense) => LOOK,
                        Err(error) => {
                            tracing::warn!(target: "usb", %error, "the USB broker is not up to date");
                            if find(&config.state_dir).is_none() {
                                lock(&self.usb.state).trouble = error.to_string();
                            }
                            AGAIN
                        }
                    };
                }
                self.keep_broker(&config, bridge).await;
                #[cfg(target_os = "linux")]
                self.clone().prepare_linux(&config);
            }
            tokio::select! {
                () = sleep(LOOK) => {}
                () = self.usb.wake.notified() => due = Instant::now(),
            }
        }
    }

    async fn bring_broker(&self, config: &Config) -> Result<(), SupplyError> {
        let license = self.license_token().ok_or(SupplyError::NoLicense)?;
        let release = self.cloud.usb_broker(&license).await?;
        let (home, sha256) = (folder(&config.state_dir), release.sha256.clone());
        // The server says no version of it.
        let (program, mark) = (home.join(file_name()), home.join("archive.sha256"));
        if program.is_file() && fs::read_to_string(&mark).is_ok_and(|m| m.trim().eq_ignore_ascii_case(&sha256)) {
            return Ok(());
        }
        let ready = download::one_program(&self.cloud, release, &file_name(), &home).await?;
        if program.is_file() && self.usb.ask(json!({ "cmd": "status" })).await.is_ok_and(|a| a.sessions.is_some_and(|s| !s.is_empty())) {
            return Err(SupplyError::InUse);
        }
        self.usb.stop().await;
        tokio::task::spawn_blocking(move || ready.install()).await.map_err(io::Error::other)??;
        files::replace(&mark, sha256.as_bytes())?;
        tracing::info!(target: "usb", "the USB broker is here");
        Ok(())
    }

    async fn keep_broker(&self, config: &Config, bridge: Option<SocketAddr>) {
        let Some(program) = find(&config.state_dir) else { return };
        let license = config.state_dir.join("rustshine/entitlement.token");
        let setup = Setup { secret: config.master_key.clone(), port: config.usb_passthrough_port, licensed: license.is_file() };
        let home = program.parent().unwrap_or(Path::new("")).to_owned();
        let log = config.state_dir.join("logs/usb-broker.log");
        let mut running = self.usb.running.lock().await;
        if let Some((process, with)) = running.process.take() {
            if process.running() && with == setup {
                running.process = Some((process, with));
                return;
            }
            if process.running() {
                process.stop().await;
            } else if let Some(line) = last_line(&log) {
                tracing::warn!(target: "usb", line, "the USB broker ended");
                lock(&self.usb.state).trouble = line;
            }
        }
        // Perhaps that of another agent, which is not ours to end.
        if TcpStream::connect(self.usb.control).await.is_ok() {
            lock(&self.usb.state).trouble = format!("another program is at {}", self.usb.control);
            return;
        }
        let port = free_port(setup.port);
        let mut args = vec!["--role".into(), "agent".into(), "--listen".into(), format!("0.0.0.0:{port}"), "--control".into(), self.usb.control.to_string(), "--secret".into(), setup.secret.clone()];
        if let Some(bridge) = bridge {
            args.extend(["--tsnet-bridge".into(), bridge.to_string()]);
        }
        if setup.licensed {
            args.extend(["--entitlement-file".into(), license.to_string_lossy().into_owned()]);
            if !hwid::get().is_empty() {
                args.extend(["--hardware-id".into(), hwid::get().to_owned()]);
            }
        }
        let policy = config.state_dir.join("usb_policy.json").to_string_lossy().into_owned();
        let plan = Plan { program, args, env: vec![("USBRIDGE_USB_POLICY_FILE", policy)], folder: home, log, note: config.state_dir.join("usb-broker.pid") };
        match Process::start(&plan).await {
            Ok(process) => {
                if port != setup.port {
                    tracing::warn!(target: "usb", wanted = setup.port, port, "the port is taken; using another one");
                }
                lock(&self.usb.state).port = port;
                running.process = Some((process, setup));
            }
            Err(error) => return lock(&self.usb.state).trouble = error.to_string(),
        }
        drop(running);
        self.greet_broker().await;
    }

    /// A new one knows nothing of what was chosen.
    async fn greet_broker(&self) {
        for _ in 0..50 {
            if self.usb.ask(json!({ "cmd": "ping" })).await.is_ok() {
                lock(&self.usb.state).trouble.clear();
                let mode = self.usb.text_mode();
                if mode != TextMode::default()
                    && let Err(error) = self.usb.tell_text_mode(mode).await
                {
                    tracing::warn!(target: "usb", %error, "text is typed key by key");
                }
                return;
            }
            sleep(Duration::from_millis(200)).await;
        }
    }

    /// Asks for what is missing, but only once: later there are buttons.
    #[cfg(target_os = "linux")]
    fn prepare_linux(self: Arc<Self>, config: &Config) {
        let asked = config.state_dir.join("usb-autosetup-tried");
        if asked.exists() || fs::write(&asked, "").is_err() {
            return;
        }
        tokio::task::spawn_blocking(|| {
            let done = if usbip::has_driver() { Ok(()) } else { usbip::install_driver(&[]) }.and_then(|()| usbip::allow_attach());
            if let Err(error) = done {
                tracing::warn!(target: "usb", %error, "this computer is not ready for USB devices");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_read_without_colours() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        fs::write(&log, "one\n\x1b[31mERROR\x1b[0m port 8090 is taken\n\n").unwrap();
        assert_eq!(last_line(&log).unwrap(), "ERROR port 8090 is taken");
        assert_eq!(last_line(folder.path()), None);
    }

    #[tokio::test]
    async fn takes_the_next_port() {
        let taken = hold(0).unwrap();
        #[cfg(unix)]
        let taken = taken.listen(1).unwrap();
        let port = taken.local_addr().unwrap().port();
        assert!(free_port(port) != port || port > u16::MAX - OTHER_PORTS);
        drop(taken);
        assert_eq!(free_port(port), port);
    }

    #[tokio::test]
    async fn asks_the_broker() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let usb = Usb::new(listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut line = String::new();
                BufReader::new(&mut stream).read_line(&mut line).await.unwrap();
                let asked: Value = serde_json::from_str(&line).unwrap();
                let answer = match asked["cmd"].as_str() {
                    Some("text_mode") if asked["mode"] == "clipboard" => json!({ "ok": true }),
                    Some("text_mode") => json!({ "ok": false, "error": "no" }),
                    _ => json!({ "sessions": null, "dongle": { "fw": "1.2", "attached": true } }),
                };
                stream.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
            }
        });
        let answer = usb.ask(json!({ "cmd": "status" })).await.unwrap();
        assert!(answer.sessions.is_none() && answer.dongle.unwrap().firmware == "1.2");
        usb.set_text_mode(TextMode::Clipboard).await.unwrap();
        assert_eq!(usb.set_text_mode(TextMode::Keys).await.unwrap_err().to_string(), "the USB broker refuses: no");
        assert_eq!((TextMode::parse("clipboard"), TextMode::parse("x")), (Some(TextMode::Clipboard), None));
    }
}
