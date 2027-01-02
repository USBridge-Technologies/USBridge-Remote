//! The streamer: a program of its own that captures the screen. The agent
//! only finds it, sets it up, keeps it running and asks it things.

pub mod apps;
mod conf;
pub mod kind;
pub(crate) mod launch;
pub mod outputs;
pub mod picture;
pub(crate) mod process;
mod session;
pub mod trust;
mod web;

use std::{io, net::SocketAddr, sync::{Arc, Mutex, OnceLock, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

use chrono::Utc;
use tokio::{net::UdpSocket, sync::Notify, time::sleep};
use usbridge_agent_admin::types::{HostApp, Moonlight};
use usbridge_agent_host::screens::{Screens, made::Named};
use usbridge_core::crypto;

use crate::{config::Config, engine::lock, net};
use kind::{Family, Kind, Places};
use process::Process;
use session::Follow;
use trust::Trust;
pub use web::rights;
use web::Web;

/// How often to look at it.
const TICK: Duration = Duration::from_secs(2);
/// It may take long to find its encoders.
const READY: Duration = Duration::from_secs(45);
/// Silent for this long while it runs: it hangs.
const HANGS: Duration = Duration::from_secs(60);
/// Every client of USBridge and Moonlight has this in its certificate.
const NO_NAME: &str = "NVIDIA GameStream Client";
const PAIRING: Duration = Duration::from_secs(120);
const PORTS_FREE: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum StreamerError {
    #[error("no streamer is running")]
    NotRunning,
    #[error("{0} is not installed")]
    NotInstalled(&'static str),
    #[error("{0}")]
    NotBrought(String),
    #[error("another program uses port {0}")]
    PortTaken(u16),
    #[error("the streamer took no password: {0}")]
    NoPassword(String),
    #[error("the streamer does not answer: {0}")]
    Silent(String),
    #[error("the streamer refused: {0}")]
    Refused(String),
    #[error("the streamer's answer makes no sense")]
    Unclear,
    #[error("no client waits for a PIN")]
    NobodyPairs,
    #[error("wrong PIN, or the client gave up")]
    WrongPin,
    #[error("there is no such client")]
    NoSuchClient,
    #[error("every application needs a name")]
    NamelessApp,
    #[error("no identity could be made: {0}")]
    Identity(String),
    #[error(transparent)]
    File(#[from] io::Error),
}

type Result<T, E = StreamerError> = std::result::Result<T, E>;

struct Live {
    process: Process,
    web: Web,
    /// Signs what is asked of it as if it were the owner.
    secret: String,
    raw_pen: bool,
    log: Follow,
    /// When it was asked, and what it said.
    codecs: Option<(Instant, u32)>,
    silent_since: Option<Instant>,
}

/// How long it took to come to another streamer.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Switched {
    pub stopped: Option<Kind>,
    pub stop: Duration,
    pub start: Duration,
}

pub struct Streamer {
    pub places: Places,
    screens: Arc<Mutex<Box<dyn Screens>>>,
    trust: Arc<Trust>,
    http: reqwest::Client,
    pub(crate) kind: Mutex<Kind>,
    /// Where it brings what browsers send for the agent.
    pub(crate) bridge: OnceLock<SocketAddr>,
    live: Mutex<Option<Live>>,
    /// Whoever starts or stops it holds this until it is done.
    work: tokio::sync::Mutex<()>,
    in_session: AtomicBool,
    /// It has to start anew, but not while somebody looks at the screen.
    stale: AtomicBool,
    wake: Notify,
    trouble: Mutex<String>,
}

/// How long to wait before the next start, after so many that went wrong.
fn pause(failures: u32) -> Duration {
    if failures == 0 { Duration::ZERO } else { Duration::from_millis(500 << (failures - 1).min(6)).min(Duration::from_secs(30)) }
}

/// The one the owner chose, or the best there is.
fn choose(config: &Config, places: &Places) -> Kind {
    match Kind::parse(&config.preferred_backend) {
        Some(kind) if places.program(kind).is_some() => kind,
        _ if places.program(Kind::Usbridge).is_some() || places.program(Kind::Sunshine).is_none() => Kind::Usbridge,
        _ => Kind::Sunshine,
    }
}

impl Streamer {
    pub fn new(places: Places, config: &Config, screens: Arc<Mutex<Box<dyn Screens>>>) -> Self {
        Self {
            screens,
            trust: Arc::new(Trust::new(places.clone())),
            http: web::http(),
            kind: Mutex::new(choose(config, &places)),
            bridge: OnceLock::new(),
            places,
            live: Mutex::default(),
            work: tokio::sync::Mutex::default(),
            in_session: AtomicBool::new(false),
            stale: AtomicBool::new(false),
            wake: Notify::new(),
            trouble: Mutex::default(),
        }
    }

    pub fn kind(&self) -> Kind {
        *lock(&self.kind)
    }

    pub fn name(&self) -> &'static str {
        self.kind().title()
    }

    pub fn running(&self) -> bool {
        lock(&self.live).as_ref().is_some_and(|l| l.process.running())
    }

    /// Why it does not run, if it should.
    pub fn trouble(&self) -> String {
        lock(&self.trouble).clone()
    }

    /// Somebody's picture is being sent.
    pub fn in_session(&self) -> bool {
        self.in_session.load(Ordering::Relaxed)
    }

    /// A pen may come with everything it knows, not only its place.
    pub fn takes_raw_pen(&self) -> bool {
        lock(&self.live).as_ref().is_some_and(|l| l.raw_pen)
    }

    /// The name and password for its own page.
    pub fn login(&self) -> (String, String) {
        lock(&self.live).as_ref().map(|l| (l.web.kind.login().to_owned(), l.web.password.clone())).unwrap_or_default()
    }

    fn web(&self) -> Result<Web> {
        lock(&self.live).as_ref().filter(|l| l.process.running()).map(|l| l.web.clone()).ok_or(StreamerError::NotRunning)
    }

    // Settings of its own.

    pub fn setting(&self, key: &str) -> String {
        self.places.config(self.kind()).map(|path| conf::get(&path, key)).unwrap_or_default()
    }

    /// Tells if anything is different now. It needs a restart to notice.
    pub fn set(&self, values: &[(&str, &str)]) -> Result<bool> {
        Ok(match self.places.config(self.kind()) {
            Some(path) => conf::set(&path, values)?,
            None => false,
        })
    }

    // Running.

    /// Keeps it running. The settings are asked for at each start.
    pub async fn look_after(&self, config: impl Fn() -> Config) {
        let mut failures = 0;
        let mut next = Instant::now();
        loop {
            let ended = lock(&self.live).as_ref().map(|l| l.process.ended());
            let wait = next.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(1), TICK);
            let known = ended.is_some();
            tokio::select! {
                () = async { match ended { Some(ended) => ended.await, None => std::future::pending().await } } => {}
                () = sleep(if known { TICK } else { wait }) => {}
                () = self.wake.notified() => next = Instant::now(),
            }
            let _work = self.work.lock().await;
            if self.running() {
                self.check(&config).await;
                continue;
            }
            if let Some(dead) = lock(&self.live).take() {
                failures = if dead.process.started.elapsed() < TICK { failures + 1 } else { 0 };
                next = Instant::now() + pause(failures);
                self.in_session.store(false, Ordering::Relaxed);
            }
            if Instant::now() < next {
                continue;
            }
            match self.start(&config()).await {
                Ok(()) => {}
                // It may be put there at any time.
                Err(StreamerError::NotInstalled(_)) => next = Instant::now() + TICK,
                Err(error) => {
                    failures += 1;
                    next = Instant::now() + pause(failures);
                    self.complain(&error);
                }
            }
        }
    }

    /// Says the same thing only once.
    fn complain(&self, error: &StreamerError) {
        let text = error.to_string();
        let mut trouble = lock(&self.trouble);
        if *trouble != text {
            tracing::warn!(target: "streamer", kind = self.kind().id(), %error, "does not start");
            *trouble = text;
        }
    }

    async fn check(&self, config: &impl Fn() -> Config) {
        let Ok(web) = self.web() else { return };
        let active = web.in_session().await;
        let answers = active.is_some() || web.ready().await;
        let log = if web.kind == Kind::Rubylight { self.places.data(Family::Sunshine).join("logs/butterpollo.log") } else { self.places.log() };
        let mut hangs = false;
        if let Some(live) = lock(&self.live).as_mut() {
            let active = active.unwrap_or_else(|| web.kind.family() == Family::Sunshine && live.log.active(&log));
            self.in_session.store(active, Ordering::Relaxed);
            live.silent_since = if answers { None } else { live.silent_since.or(Some(Instant::now())) };
            // Rarely, and never while it works for somebody.
            hangs = !active && live.silent_since.is_some_and(|since| since.elapsed() > HANGS);
        }
        let stale = self.stale.load(Ordering::Relaxed) && !self.in_session();
        if hangs || stale {
            tracing::info!(target: "streamer", hangs, "starting it anew");
            self.halt().await;
            if let Err(error) = self.start(&config()).await {
                self.complain(&error);
            }
        }
    }

    /// `work` has to be held.
    async fn start(&self, config: &Config) -> Result<()> {
        let kind = self.kind();
        if self.places.program(kind).is_none() {
            return Err(StreamerError::NotInstalled(kind.title()));
        }
        // Perhaps the owner's own Sunshine: that is not the agent's to end.
        if config.sunshine_port < 6 || net::is_open(config.sunshine_port).await {
            return Err(StreamerError::PortTaken(config.sunshine_port));
        }
        let made = self.virtual_monitor().await;
        let (mut plan, web) = launch::prepare(kind, &self.places, &self.trust, config, &self.http, made).await?;
        if let Some(bridge) = self.bridge.get().filter(|_| kind == Kind::Usbridge) {
            plan.args.extend(["--usbpass-bridge-addr".into(), bridge.to_string()]);
        }
        let raw_pen = kind == Kind::Usbridge || launch::has_usb_bridge(kind, &plan).await;
        let plan = {
            let (mut plan, places, config) = (plan, self.places.clone(), config.clone());
            tokio::task::spawn_blocking(move || {
                launch::with_rights(kind, &places, &config, &mut plan);
                plan
            }).await.map_err(io::Error::other)?
        };
        let log = Follow::from_end(&plan.log);
        let process = Process::start(&plan).await?;
        *lock(&self.live) = Some(Live { process, web, secret: config.master_key.clone(), raw_pen, log, codecs: None, silent_since: None });
        self.stale.store(false, Ordering::Relaxed);
        lock(&self.trouble).clear();
        Ok(())
    }

    /// What the virtual monitor will be called, if that is to be captured.
    async fn virtual_monitor(&self) -> Option<Named> {
        if !self.pin().starts_with(outputs::VIRTUAL) {
            return None;
        }
        let screens = self.screens.clone();
        match tokio::task::spawn_blocking(move || lock(&screens).named()).await.map_err(io::Error::other) {
            Ok(Ok(named)) => Some(named),
            Ok(Err(error)) => {
                tracing::warn!(target: "streamer", %error, "it cannot be told of the virtual monitor");
                None
            }
            Err(_) => None,
        }
    }

    /// `work` has to be held.
    async fn halt(&self) {
        let Some(live) = lock(&self.live).take() else { return };
        let port = live.web.port;
        live.process.stop().await;
        self.in_session.store(false, Ordering::Relaxed);
        // The next one needs the same ports.
        let until = Instant::now() + PORTS_FREE;
        while !ports_free(port).await && Instant::now() < until {
            sleep(Duration::from_millis(50)).await;
        }
    }

    async fn wait_ready(&self) -> Result<()> {
        let until = Instant::now() + READY;
        loop {
            let web = self.web()?;
            if web.ready().await {
                return Ok(());
            }
            if Instant::now() > until {
                return Err(StreamerError::Silent("it takes too long to start".into()));
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    pub async fn stop(&self) {
        let _work = self.work.lock().await;
        self.halt().await;
    }

    pub async fn restart(&self, config: &Config) -> Result<Switched> {
        let _work = self.work.lock().await;
        self.come_to(self.kind(), config).await
    }

    /// `work` has to be held.
    async fn come_to(&self, kind: Kind, config: &Config) -> Result<Switched> {
        let begin = Instant::now();
        let stopped = self.running().then(|| self.kind());
        self.halt().await;
        let stop = begin.elapsed();
        *lock(&self.kind) = kind;
        self.start(config).await?;
        self.wait_ready().await?;
        Ok(Switched { stopped, stop, start: begin.elapsed() - stop })
    }

    /// Restarts it now, or as soon as nobody uses it. Tells if it has to wait.
    pub fn restart_when_idle(&self) -> bool {
        let running = self.running();
        self.stale.store(running, Ordering::Relaxed);
        if running {
            self.wake.notify_one();
        }
        running && self.in_session()
    }

    /// Takes another streamer. What ran before goes on if that one is missing.
    pub async fn switch(&self, kind: Kind, config: &Config) -> Result<Switched> {
        if self.places.program(kind).is_none() {
            return Err(StreamerError::NotInstalled(kind.title()));
        }
        let _work = self.work.lock().await;
        if self.kind() == kind && self.running() {
            return Ok(Switched::default());
        }
        self.come_to(kind, config).await
    }

    /// Puts another version in its place, and goes on with that one.
    pub async fn replace(&self, kind: Kind, config: &Config, install: impl FnOnce() -> io::Result<()> + Send + 'static) -> io::Result<()> {
        let _work = self.work.lock().await;
        let ran = self.kind() == kind && self.running();
        if ran {
            self.halt().await;
        }
        let done = tokio::task::spawn_blocking(install).await.unwrap_or_else(|_| Err(io::Error::other("the update stopped halfway")));
        if ran && let Err(error) = self.start(config).await {
            self.complain(&error);
        }
        self.wake.notify_one();
        done
    }

    // Paired clients.

    pub async fn clients(&self) -> Vec<Moonlight> {
        let family = self.kind().family();
        let named = match self.web() {
            Ok(web) => web.clients().await.unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        // Moonlight gives every client the same id: only the certificate
        // tells them apart.
        self.trust.clients(family).into_iter().map(|client| {
            let named = || named.iter().find(|n| [&client.id, &client.uuid, &client.fingerprint].contains(&&n.id)).map(|n| n.name.clone());
            let name = Some(client.name.clone()).filter(|n| !n.is_empty()).or_else(named).filter(|n| n != NO_NAME).unwrap_or_default();
            Moonlight { name, since: client.since(), uuid: client.fingerprint }
        }).collect()
    }

    pub fn is_paired(&self, fingerprint: &str) -> bool {
        self.trust.fingerprints(self.kind().family()).contains(fingerprint)
    }

    /// The PIN a Moonlight client shows while it pairs.
    pub async fn submit_pin(&self, pin: &str) -> Result<()> {
        let web = self.web()?;
        let family = web.kind.family();
        let before = self.trust.fingerprints(family);
        web.submit_pin(pin).await?;
        // The client is on the list only when it is done.
        let trust = self.trust.clone();
        tokio::spawn(async move {
            let until = Instant::now() + PAIRING;
            while Instant::now() < until {
                match trust.take_new(family, &before) {
                    Ok(true) => return,
                    Ok(false) => sleep(Duration::from_millis(250)).await,
                    Err(error) => return tracing::warn!(target: "streamer", %error, "the new client is known to one streamer only"),
                }
            }
        });
        Ok(())
    }

    /// A client tells what its device is called. One that is `pairing` is on
    /// the list only in a moment.
    pub fn introduce(&self, fingerprint: &str, name: &str, pairing: bool) {
        let (trust, fingerprint, name) = (self.trust.clone(), fingerprint.to_owned(), name.to_owned());
        tokio::spawn(async move {
            let until = Instant::now() + if pairing { PAIRING } else { Duration::ZERO };
            loop {
                match trust.call(&fingerprint, &name) {
                    Ok(false) if Instant::now() < until => sleep(Duration::from_millis(250)).await,
                    Ok(_) => return,
                    Err(error) => return tracing::warn!(target: "streamer", %error, "the name of a client is not saved"),
                }
            }
        });
    }

    /// Forgets a client, by its certificate or by what a streamer calls it.
    pub async fn unpair(&self, name: &str) -> Result<()> {
        let family = self.kind().family();
        let client = self.trust.find(family, name).ok_or(StreamerError::NoSuchClient)?;
        if let Ok(web) = self.web() {
            let id = match family {
                Family::Sunshine if !client.uuid.is_empty() => &client.uuid,
                Family::Punktfunk => &client.fingerprint,
                _ => &client.id,
            };
            let alone = self.trust.clients(family).iter().filter(|c| c.id == *id).count() <= 1;
            // It would forget all that call themselves the same.
            let done = if family == Family::Usbridge && !alone { Err(StreamerError::Unclear) } else { web.unpair(id).await };
            if let Err(error) = done {
                tracing::warn!(target: "streamer", %error, "forgets the client when it starts anew");
                self.trust.remove(&client.fingerprint)?;
                self.restart_when_idle();
                return Ok(());
            }
        }
        self.trust.remove(&client.fingerprint)
    }

    /// It can keep a client from what it may not do.
    pub fn can_limit(&self) -> bool {
        self.kind().family() == Family::Sunshine
    }

    pub async fn limit(&self, fingerprint: &str, rights: u32) -> Result<()> {
        let client = self.trust.find(Family::Sunshine, fingerprint).filter(|_| self.can_limit()).ok_or(StreamerError::NoSuchClient)?;
        self.web()?.limit(if client.uuid.is_empty() { &client.id } else { &client.uuid }, &client.name, rights).await
    }

    // Clients in a browser.

    /// Cuts a guest's stream.
    pub fn kick(&self, share: &str) {
        let Some(secret) = lock(&self.live).as_ref().filter(|l| l.web.kind == Kind::Usbridge && l.process.running()).map(|l| l.secret.clone()) else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let time = Utc::now().timestamp().to_string();
        let signature = crypto::sign_request(secret.as_bytes(), "POST", "/webrtc/kick", &time, share.as_bytes());
        let request = self.http.post(format!("http://127.0.0.1:{}/webrtc/kick", self.places.signalling)).header("X-Auth-Timestamp", time).header("X-Auth-Signature", signature).body(share.to_owned());
        runtime.spawn(async move {
            if let Err(error) = request.send().await {
                tracing::warn!(target: "streamer", %error, "a guest's stream may go on");
            }
        });
    }

    /// Where a browser talks to it, while it does.
    pub fn signalling(&self) -> Result<(reqwest::Client, String)> {
        match self.web()?.kind {
            Kind::Usbridge => Ok((self.http.clone(), format!("http://127.0.0.1:{}", self.places.signalling))),
            _ => Err(StreamerError::NotRunning),
        }
    }

    // Applications.

    pub fn apps(&self) -> Result<Vec<HostApp>> {
        apps::load(&self.places)
    }

    /// Tells if clients see the new list only after the present stream.
    pub fn set_apps(&self, list: Vec<HostApp>) -> Result<bool> {
        apps::save(&self.places, list)?;
        Ok(match self.kind().family() {
            Family::Sunshine => self.restart_when_idle(),
            Family::Punktfunk => {
                apps::write_for_punktfunk(&self.places)?;
                false
            }
            // It reads the list each time.
            Family::Usbridge => false,
        })
    }
}

async fn ports_free(admin: u16) -> bool {
    let base = admin.saturating_sub(1);
    let (a, b, c, d) = tokio::join!(net::is_open(base.saturating_sub(5)), net::is_open(base), net::is_open(admin), net::is_open(base.saturating_add(21)));
    if a || b || c || d {
        return false;
    }
    for offset in [9, 10, 11, 13] {
        if UdpSocket::bind(("0.0.0.0", base.saturating_add(offset))).await.is_err() {
            return false;
        }
    }
    true
}
