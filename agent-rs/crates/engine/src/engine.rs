//! Ties the parts together and holds the rules between them.

use std::{fs, net::SocketAddr, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::{Duration, Instant}};

use rand::RngCore;
use tokio::sync::{Notify, watch};
use usbridge_agent_admin::types::{Budget, Policy, Security, Share};
use usbridge_agent_host::{input::{Input, Notes}, screens::{self, ScreenError, Screens, Stage}, sound::{self, Silence, Sound}};
use usbridge_tailnet::NodeError;
use usbridge_clipboard::{Clipboard, Memory};

use crate::{bench::Bench, access::{Access, AccessError, Session, verify::Verifier}, account::Account, admin, api::{self, clipboard::Shared, device::{Device, Meters}}, cloud::{Claims, Cloud, CloudError, Sources}, config::{Config, ConfigError}, display::Display, download, https::Certificates, hwid, invite::Invitations, lock::{self, EngineLock}, net, permits::{self, Permits}, pin, renew::{Home, Renewal}, serve::{self, Door}, streamer::{Streamer, StreamerError, kind::Places}, supply::{Supply, SupplyError}, tailnet::Tailnet, usb::{self, Usb}, virtual_monitor::Session as Looking};

const SWEEP: Duration = Duration::from_secs(15);

/// A panic elsewhere must not lock everybody out: what the locks here guard
/// is whole at every step.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Access(#[from] AccessError),
    #[error(transparent)]
    Streamer(#[from] StreamerError),
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error(transparent)]
    Supply(#[from] SupplyError),
    #[error(transparent)]
    ShortPin(#[from] pin::TooShort),
    #[error(transparent)]
    Tailscale(#[from] NodeError),
    #[error(transparent)]
    Screens(#[from] ScreenError),
    #[error("it is still not allowed: {0}")]
    NotAllowed(std::io::Error),
    #[error("the picture for the benchmark does not come: {0}")]
    Picture(String),
    #[error("the sound cannot be switched: {0}")]
    Sound(std::io::Error),
    #[error("the administrator PIN is needed, or it is wrong")]
    PinNeeded,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("the agent is running already")]
    Busy,
    #[error("the folder for the agent's data cannot be used: {0}")]
    State(#[from] std::io::Error),
}

/// What clients take in hand on this computer.
pub struct Desk {
    pub input: Input,
    pub clipboard: Box<dyn Clipboard>,
    pub screens: Box<dyn Screens>,
    pub sound: Box<dyn Sound>,
    pub permits: Arc<dyn Permits>,
    pub home: Home,
    /// Where the program for USB devices listens to the agent.
    pub usb_control: SocketAddr,
    /// The program that brings the monitors back if this one dies.
    pub guard: Option<PathBuf>,
}

impl Desk {
    pub fn real() -> Self {
        Self { input: Input::real(), clipboard: usbridge_clipboard::real(), screens: screens::real(), sound: sound::real(), permits: Arc::new(permits::System), home: Home::real(), usb_control: usb::control(), guard: std::env::current_exe().ok() }
    }

    /// Only pretends, for tests.
    pub fn none() -> Self {
        Self { input: Input::new(Box::new(Notes::default())), clipboard: Box::new(Memory::default()), screens: Box::new(Stage::default()), sound: Box::new(Silence::default()), permits: Arc::new(permits::Granted::default()), home: Home::default(), usb_control: ([127, 0, 0, 1], 0).into(), guard: None }
    }
}

type Result<T, E = EngineError> = std::result::Result<T, E>;

pub struct Engine {
    config_path: PathBuf,
    config: Mutex<Config>,
    pub(crate) door: Door,
    pub(crate) secure_door: Door,
    pub(crate) certificates: Arc<Certificates>,
    pub(crate) tailnet: Tailnet,
    pub(crate) invitations: Invitations,
    stop: Notify,
    started: Instant,
    pub access: Access,
    pub streamer: Arc<Streamer>,
    pub(crate) cloud: Cloud,
    pub(crate) account: Account,
    pub(crate) supply: Supply,
    pub(crate) input: Mutex<Input>,
    pub(crate) clipboard: Shared,
    pub(crate) display: Display,
    pub(crate) session: tokio::sync::Mutex<Looking>,
    pub(crate) guard: Option<PathBuf>,
    pub(crate) sound: Arc<Mutex<Box<dyn Sound>>>,
    pub usb: Usb,
    pub(crate) permits: Arc<dyn Permits>,
    pub renewal: Renewal,
    pub(crate) news: crate::news::Kept,
    pub(crate) meters: Mutex<Meters>,
    pub(crate) devices: Mutex<Vec<Device>>,
    pub(crate) bench: Bench,
    _lock: EngineLock,
}

/// A folder of the system service can be seen but not written to.
fn usable(folder: &Path) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let probe = folder.join(format!(".probe-{}", std::process::id()));
    fs::write(&probe, b"")?;
    fs::remove_file(probe)
}

pub(crate) fn new_key() -> String {
    let mut key = [0; 32];
    rand::thread_rng().fill_bytes(&mut key);
    hex::encode(key)
}

/// On Linux an agent that was there before the desktop helps it along.
async fn look_after_desktop() {
    #[cfg(target_os = "linux")]
    if usbridge_agent_host::x11::is_needed() {
        loop {
            let _ = tokio::task::spawn_blocking(usbridge_agent_host::x11::follow).await;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
    std::future::pending().await
}

impl Engine {
    pub fn open(config_path: &Path) -> Result<Arc<Self>> {
        Self::open_with(config_path, Places::new, Sources::default(), Desk::real())
    }

    /// With its streamers somewhere else, and from somewhere else, and on
    /// another desk.
    pub fn open_with(config_path: &Path, places: impl FnOnce(&Path) -> Places, sources: Sources, desk: Desk) -> Result<Arc<Self>> {
        usbridge_core::init_tls();
        let mut config = Config::load(config_path)?;
        if let Err(error) = usable(&config.state_dir) {
            let own = Config::default().state_dir;
            if own == config.state_dir {
                return Err(error.into());
            }
            tracing::warn!(target: "engine", folder = %config.state_dir.display(), %error, "not writable; using {}", own.display());
            usable(&own)?;
            config.state_dir = own;
        }
        let _lock = lock::take(&config.state_dir)?.ok_or(EngineError::Busy)?;
        if config.master_key.trim().is_empty() {
            config.master_key = new_key();
            config.save(config_path)?;
        }
        let places = places(&config.state_dir);
        download::recover(&places);
        let display = Display::new(desk.screens);
        let streamer = Arc::new(Streamer::new(places, &config, display.screens.clone()));
        let license = Claims::read(&config.entitlement_token, &sources.backend_key, hwid::get());
        let ended = {
            let streamer = streamer.clone();
            move |share: &str| streamer.kick(share)
        };
        let access = Access::open(&config.state_dir, Verifier::new(&sources.backend_key, hwid::get()), ended)?;
        let clipboard_limit = config.clipboard_max_bytes;
        Ok(Arc::new(Self {
            config_path: config_path.to_owned(),
            door: Door::new(Some(config.address())),
            secure_door: Door::new(config.secure_address()),
            certificates: Arc::new(Certificates::new(config.state_dir.join("web-tls"))),
            tailnet: Tailnet::default(),
            invitations: Invitations::default(),
            config: Mutex::new(config),
            stop: Notify::new(),
            started: Instant::now(),
            access,
            streamer,
            account: Account::new(license),
            supply: Supply::default(),
            input: Mutex::new(desk.input),
            clipboard: Shared::new(desk.clipboard, clipboard_limit),
            display,
            session: tokio::sync::Mutex::default(),
            guard: desk.guard,
            sound: Arc::new(Mutex::new(desk.sound)),
            usb: Usb::new(desk.usb_control),
            permits: desk.permits,
            renewal: Renewal::new(desk.home),
            news: Default::default(),
            meters: Mutex::default(),
            devices: Mutex::default(),
            bench: Bench::default(),
            cloud: Cloud::new(sources),
            _lock,
        }))
    }

    /// Works until told to stop.
    pub async fn run(self: Arc<Self>, socket: &Path) -> std::io::Result<()> {
        let window = admin::Server::bind(socket)?;
        let bridge = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let _ = self.streamer.bridge.set(bridge.local_addr()?);
        tokio::select! {
            () = window.run(admin::router(self.clone())) => {}
            () = serve::api(self.clone()) => {}
            () = api::bridge::open(self.clone(), bridge) => {}
            () = self.look_after_guests() => {}
            () = self.look_after_certificate() => {}
            () = self.clone().look_after_tailnet() => {}
            () = self.clone().look_after_invitations() => {}
            () = self.clone().look_after_usb() => {}
            () = self.streamer.look_after(|| self.config()) => {}
            () = self.look_after_choices() => {}
            () = self.look_after_virtual_monitor() => {}
            () = self.look_after_wifi() => {}
            () = look_after_desktop() => {}
            () = self.look_after_agent() => {}
            () = self.look_after_license() => {}
            () = self.look_after_supply() => {}
            () = self.look_after_turn() => {}
            () = self.clone().look_after_relay() => {}
            () = self.stop.notified() => tracing::info!(target: "engine", "it was told to stop"),
        }
        self.end_bench().await;
        self.streamer.stop().await;
        self.usb.stop().await;
        self.leave_no_virtual_monitor().await;
        self.wifi_as_before();
        self.leave_tailnet().await;
        self.leave_guest_network().await;
        Ok(())
    }

    /// Once, when the streamer had the time to find its monitors.
    async fn look_after_choices(&self) {
        tokio::time::sleep(SWEEP).await;
        if let Err(error) = self.forget_what_is_gone().await {
            tracing::warn!(target: "engine", %error, "a monitor or sound output that is gone stays chosen");
        }
        std::future::pending().await
    }

    async fn look_after_guests(&self) {
        let mut tick = tokio::time::interval(SWEEP);
        loop {
            tick.tick().await;
            for (share, certificate) in self.access.sweep() {
                let gone = self.streamer.unpair(&certificate).await;
                if matches!(gone, Ok(()) | Err(StreamerError::NoSuchClient))
                    && let Err(error) = self.access.forget_certificate(&share, &certificate)
                {
                    tracing::warn!(target: "engine", %error, "a certificate stays on the list");
                }
            }
        }
    }

    pub fn stop(&self) {
        self.stop.notify_one();
    }

    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    // Settings.

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    /// Nothing changes unless it could be saved.
    pub fn change(&self, change: impl FnOnce(&mut Config)) -> Result<Config> {
        let mut config = lock(&self.config);
        let mut next = config.clone();
        change(&mut next);
        next.save(&self.config_path)?;
        *config = next.clone();
        Ok(next)
    }

    /// Where clients can connect now, if they can.
    pub fn bound(&self) -> watch::Receiver<Option<SocketAddr>> {
        self.door.bound()
    }

    /// The same by HTTPS.
    pub fn secure_bound(&self) -> watch::Receiver<Option<SocketAddr>> {
        self.secure_door.bound()
    }

    pub fn listen_on(&self, host: &str, port: u16) -> Result<Config> {
        self.listen(port, |c| {
            c.listen_host = host.trim().to_owned();
            c.http_port = port;
        })
    }

    pub fn listen_securely(&self, port: u16, on: bool) -> Result<Config> {
        self.listen(port, |c| {
            c.tls_port = port;
            c.tls_enabled = Some(on);
        })
    }

    fn listen(&self, port: u16, change: impl FnOnce(&mut Config)) -> Result<Config> {
        if port == 0 {
            return Err(EngineError::Invalid("the port must be from 1 to 65535"));
        }
        let config = self.change(change)?;
        if config.https() {
            self.renew_certificate();
        }
        self.door.move_to(Some(config.address()));
        self.secure_door.move_to(config.secure_address());
        self.tailnet.look_again();
        Ok(config)
    }

    /// The link a client connects with. It holds the main token.
    pub fn pairing_link(&self) -> String {
        let config = self.config();
        let host = net::lan_address().map(|ip| net::with_port(&ip.to_string(), config.http_port)).unwrap_or_default();
        if host.is_empty() {
            return String::new();
        }
        let mut link = url::Url::parse("usbridge://connect").expect("constant URL");
        link.query_pairs_mut().append_pair("internal_host", &host);
        if let Some(me) = self.tailnet.me() {
            // The name stays if the address changes.
            let host = if me.name.contains('.') { me.name } else { me.address.to_string() };
            link.query_pairs_mut().append_pair("tailscale_host", &net::with_port(&host, config.http_port));
        }
        link.query_pairs_mut().append_pair("master_key", config.master_key.trim());
        if !hwid::get().is_empty() {
            link.query_pairs_mut().append_pair("hw_id", hwid::get());
        }
        link.into()
    }

    // Access. What takes a PIN is slow: not for the async threads.

    pub fn budget(&self) -> Budget {
        self.access.budget(self.paid())
    }

    pub fn guests_here(&self) -> Vec<Session> {
        self.access.here(self.streamer.in_session())
    }

    /// A guest at the controls could change their own rights: that takes the
    /// PIN, if there is one.
    fn check_pin(&self, pin: &str) -> Result<()> {
        let config = self.config();
        if config.admin_pin_hash.is_empty() || (!config.always_require_pin && self.guests_here().is_empty()) {
            return Ok(());
        }
        self.must_match(&config, pin)
    }

    fn must_match(&self, config: &Config, pin: &str) -> Result<()> {
        if config.admin_pin_hash.is_empty() || pin::matches(&config.admin_pin_hash, pin) {
            return Ok(());
        }
        self.access.note("admin_pin_failed", "", "");
        Err(EngineError::PinNeeded)
    }

    pub fn create_share(&self, pin: &str, name: &str, policy: Policy, lasts: i64, require_consent: bool) -> Result<Share> {
        self.check_pin(pin)?;
        Ok(self.access.create(name, policy, lasts, require_consent, self.paid())?)
    }

    pub fn update_share(&self, pin: &str, id: &str, name: &str, policy: Policy, require_consent: bool, expires_at: i64) -> Result<Share> {
        self.check_pin(pin)?;
        Ok(self.access.update(id, name, policy, require_consent, expires_at, self.paid())?)
    }

    pub fn revoke_share(&self, pin: &str, id: &str) -> Result<()> {
        self.check_pin(pin)?;
        Ok(self.revoke(id)?)
    }

    /// Without the PIN: a client with the main token may do that.
    pub(crate) fn revoke(&self, id: &str) -> Result<(), AccessError> {
        self.ending(id, |access| access.revoke(id))
    }

    fn ending(&self, id: &str, end: impl FnOnce(&Access) -> Result<(), AccessError>) -> Result<(), AccessError> {
        let invited = self.access.get(id).is_some_and(|share| !share.local);
        end(&self.access)?;
        if invited {
            self.tell_ended(id);
        }
        Ok(())
    }

    pub fn delete_share(&self, pin: &str, id: &str) -> Result<()> {
        self.check_pin(pin)?;
        Ok(self.ending(id, |access| access.delete(id))?)
    }

    pub fn kick(&self, pin: &str, id: &str) -> Result<()> {
        self.check_pin(pin)?;
        self.access.end(id, "kicked");
        Ok(())
    }

    pub fn security(&self) -> Security {
        let config = self.config();
        Security { configured: !config.admin_pin_hash.is_empty(), always_require: config.always_require_pin, disable_master_remote: config.disable_master_key_remote }
    }

    pub fn pin_matches(&self, pin: &str) -> bool {
        self.must_match(&self.config(), pin).is_ok()
    }

    /// An empty new PIN takes it away.
    pub fn set_pin(&self, current: &str, new: &str) -> Result<()> {
        self.must_match(&self.config(), current)?;
        let hash = if new.is_empty() { String::new() } else { pin::hash(new)? };
        self.change(|c| {
            c.always_require_pin &= !hash.is_empty();
            c.admin_pin_hash = hash;
        })?;
        self.access.note("admin_pin_changed", "", "");
        Ok(())
    }

    pub fn set_security(&self, pin: &str, always_require: bool, disable_master_remote: bool) -> Result<()> {
        let config = self.config();
        self.must_match(&config, pin)?;
        if always_require && config.admin_pin_hash.is_empty() {
            return Err(EngineError::Invalid("set an administrator PIN first"));
        }
        self.change(|c| {
            c.always_require_pin = always_require;
            c.disable_master_key_remote = disable_master_remote;
        })?;
        self.access.note("security_options_updated", "", "");
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An engine of its own on a port nobody else has.
    pub fn engine(folder: &Path) -> Arc<Engine> {
        engine_with(folder, Desk::none())
    }

    pub fn engine_with(folder: &Path, desk: Desk) -> Arc<Engine> {
        let path = folder.join("config.yaml");
        let config = Config { state_dir: folder.join("state"), listen_host: "127.0.0.1".into(), http_port: 0, tls_port: 0, tailscale_enabled: false, ..Default::default() };
        config.save(&path).unwrap();
        Engine::open_with(&path, Places::new, Sources::none(), desk).unwrap()
    }

    #[tokio::test]
    async fn makes_its_key_once_and_works_alone() {
        let folder = tempfile::tempdir().unwrap();
        let first = engine(folder.path());
        let key = first.config().master_key;
        assert_eq!(key.len(), 64);
        let path = folder.path().join("config.yaml");
        assert!(matches!(Engine::open(&path), Err(EngineError::Busy)));
        drop(first);
        let again = Engine::open(&path).unwrap();
        assert_eq!(again.config().master_key, key);
        assert_ne!(again.regenerate_key().await.unwrap().master_key, key);
    }

    #[test]
    fn the_pin_guards_what_a_guest_could_reach() {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine(folder.path());
        assert!(engine.set_security("", true, false).is_err(), "there is no PIN to ask for");
        engine.set_pin("", "2580").unwrap();
        // Nobody else is here and it need not always be asked.
        let share = engine.create_share("", "Anna", Policy::operator(), 0, false).unwrap();
        engine.access.hello(&(&share).into());
        assert!(matches!(engine.revoke_share("", &share.id), Err(EngineError::PinNeeded)));
        engine.kick("2580", &share.id).unwrap();
        engine.set_security("2580", true, true).unwrap();
        assert!(matches!(engine.revoke_share("1111", &share.id), Err(EngineError::PinNeeded)));
        assert!(engine.set_pin("1111", "").is_err());
        engine.set_pin("2580", "").unwrap();
        assert_eq!(engine.security(), Security { disable_master_remote: true, ..Default::default() });
    }
}
