//! One connection to one machine, from finding it to closing it. What the
//! user sees of it is in `pages::session`.

pub mod bench;
pub mod choices;
pub mod clipboard;
pub mod controls;
pub mod images;
pub mod keyboard;
pub mod media;
pub mod note;
pub mod touch;
pub mod pads;
pub mod uplink;
pub mod usb;
pub mod vision;

use std::{sync::{Arc, Mutex, atomic::{AtomicU32, Ordering}}, time::Duration};

use tokio::{sync::OnceCell, task::AbortHandle, time::timeout};
use usbridge_core::{
    api::{AgentClient, ApiError, types::{DeviceInfo, DeviceStart, VideoInfo, VirtualDisplay}},
    connection::SavedConnection,
    storage::Storage,
    gamestream::{self, GameStreamClient, GameStreamError, Identity, LaunchOptions, Machine, Pins, Ports, Step, negotiate},
    route::Router,
    settings::VideoPreferences,
};
use usbridge_stream::{Event, SessionConfig, VideoFormats, Window};

use crate::{app::{App, lock}, host::devices::{self, Kind}, tailnet::Streamer};
use media::{Media, MediaError, Request};

/// A host brings its virtual monitor up within this.
const PREPARE: Duration = Duration::from_secs(20);
const FAREWELL: Duration = Duration::from_millis(1500);

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("This machine is only reachable through Tailscale. Turn Tailscale on and sign in first.")]
    NoTailnet,
    #[error("This connection has no address.")]
    NoAddress,
    #[error(transparent)]
    Agent(#[from] ApiError),
    #[error(transparent)]
    Streamer(#[from] GameStreamError),
    #[error(transparent)]
    Media(#[from] MediaError),
    #[error("The machine has no other screen to show.")]
    NoScreen,
    #[error("The stream stopped unexpectedly.")]
    Stopped,
}

/// The machine a session is with.
pub struct Target {
    pub host: String,
    /// `None` for a GameStream host without an agent.
    pub agent: Option<AgentClient>,
    pub info: Option<VideoInfo>,
    /// It has one picture only: that of the computer it is plugged into.
    pub kvm: bool,
    /// In place of what the settings say.
    pub video: Option<VideoPreferences>,
    places_on_desktop: OnceCell<bool>,
}

impl Target {
    /// Whether the mouse is placed on the desktop alone, without the black
    /// bars the stream may have around it.
    async fn places_on_desktop(&self) -> bool {
        let Some(agent) = &self.agent else { return false };
        let ask = async || agent.device_info().await.map(|i| matches!(i.agent_protocol.as_str(), "pro" | "free" | "enterprise"));
        self.places_on_desktop.get_or_try_init(ask).await.copied().unwrap_or(false)
    }

    /// The same machine, asked anew what it can stream.
    pub async fn again(&self, video: Option<VideoPreferences>) -> Result<Self, ApiError> {
        let info = match &self.agent {
            Some(agent) => Some(agent.video_info().await?),
            None => None,
        };
        Ok(Self { host: self.host.clone(), agent: self.agent.clone(), info, kvm: self.kvm, video, places_on_desktop: self.places_on_desktop.clone() })
    }
}

/// A virtual screen to make for the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualScreen {
    pub refresh: u32,
    pub primary: bool,
    pub exclusive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Whatever the machine streams now.
    Current,
    Physical,
    Virtual(VirtualScreen),
}

#[derive(Default)]
struct State {
    /// Counts connections and restarts, so what an earlier one still reports
    /// is not taken for news of this one.
    generation: u64,
    task: Option<AbortHandle>,
    target: Option<Arc<Target>>,
    media: Option<Arc<Media>>,
}

#[derive(Default)]
pub struct Remote {
    state: Mutex<State>,
    turn: Arc<tokio::sync::Mutex<()>>,
    /// A streamer pairs with one at a time.
    pairing: tokio::sync::Mutex<()>,
    identity: OnceCell<Arc<Identity>>,
    pins: std::sync::OnceLock<Arc<Pins>>,
    /// The app to start, 0 for the desktop.
    pub app: AtomicU32,
}

/// News of a session, for the screen.
#[derive(Debug)]
pub enum News {
    Step(Step),
    Live,
    Ended,
    Failed(String),
    Touched,
}

impl Remote {
    pub fn media(&self) -> Option<Arc<Media>> {
        lock(&self.state).media.clone()
    }

    pub fn target(&self) -> Option<Arc<Target>> {
        lock(&self.state).target.clone()
    }

    pub fn is_current(&self, generation: u64) -> bool {
        lock(&self.state).generation == generation
    }

    /// Waits until the last stream is over at this end.
    async fn idle(&self) {
        drop(self.turn.lock().await);
    }

    /// Ends what runs and starts counting anew.
    fn next(&self, app: &App) -> u64 {
        let mut state = lock(&self.state);
        state.generation += 1;
        if let Some(task) = state.task.take() {
            task.abort();
            // A start it is in the middle of cannot be aborted, only told.
            usbridge_stream::interrupt();
        }
        if let Some(media) = state.media.take() {
            app.runtime.spawn_blocking(move || media.stop());
        }
        state.generation
    }

    fn keep(&self, generation: u64, task: AbortHandle) {
        let mut state = lock(&self.state);
        if state.generation == generation {
            state.task = Some(task);
        }
    }

    /// The certificate all machines know this client by. Making a new one
    /// takes a moment.
    async fn identity(&self, storage: &Storage) -> Result<Arc<Identity>, GameStreamError> {
        let load = || async {
            let folder = Identity::shared_dir().unwrap_or_else(|| storage.path("moonlight"));
            let made = tokio::task::spawn_blocking(move || Identity::load_or_create(&folder)).await;
            made.map_err(|e| GameStreamError::Identity(e.to_string()))?.map(Arc::new)
        };
        self.identity.get_or_try_init(load).await.cloned()
    }
}

/// Finds the machine and asks what it can stream.
pub fn open(app: &Arc<App>, connection: SavedConnection, done: impl FnOnce(&Arc<App>, u64, Result<Arc<Target>, ConnectError>) + Send + 'static) {
    let generation = app.remote.next(app);
    lock(&app.remote.state).target = None;
    let this = app.clone();
    let task = app.runtime.spawn(async move {
        let result = find(&this, connection).await.map(Arc::new);
        if let Ok(target) = &result {
            let mut state = lock(&this.remote.state);
            if state.generation != generation {
                return;
            }
            state.target = Some(target.clone());
        }
        done(&this, generation, result);
    });
    app.remote.keep(generation, task.abort_handle());
}

/// Talks to that machine's streamer and to no other.
async fn client(app: &App, streamer: &Streamer, agent: Option<&AgentClient>, host: &str) -> Result<GameStreamClient, GameStreamError> {
    let pins = app.remote.pins.get_or_init(|| Pins::load(app.storage.clone())).clone();
    GameStreamClient::new(&streamer.host, streamer.ports, app.remote.identity(&app.storage).await?, Machine::new(pins, agent, host))
}

async fn find(app: &App, connection: SavedConnection) -> Result<Target, ConnectError> {
    let host = connection.dial_host().ok_or(ConnectError::NoAddress)?.to_owned();
    let route = app.tailnet.route(&host).await.ok_or(ConnectError::NoTailnet)?;
    let agent = AgentClient::new(&route, &connection.master_key);
    let (video, device) = tokio::join!(agent.video_info(), agent.device_info());
    let kvm = device.is_ok_and(|info| devices::is_kvm(&info));
    let (agent, info) = match video {
        Ok(info) => (Some(agent), Some(info)),
        // Something else answers there, or nothing does: a plain streamer.
        Err(error @ (ApiError::Unsupported | ApiError::Unreachable(_) | ApiError::Malformed(_))) => {
            tracing::info!(target: "video", %error, "no agent, trying the streamer itself");
            let streamer = app.tailnet.streamer(&host, Ports::default()).await.ok_or(ConnectError::NoTailnet)?;
            let client = client(app, &streamer, None, &host).await?;
            // Of the two reasons, the agent's is the one to act on.
            if client.server_info().await.is_err() {
                return Err(error.into());
            }
            (None, None)
        }
        Err(error) => return Err(error.into()),
    };
    Ok(Target { host, agent, info, kvm, video: None, places_on_desktop: OnceCell::new() })
}

/// Starts the stream, or starts it over with other settings.
pub fn stream(app: &Arc<App>, target: Arc<Target>, screen: Screen, parent: Window, report: impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static) -> u64 {
    let generation = app.remote.next(app);
    lock(&app.remote.state).target = Some(target.clone());
    let this = app.clone();
    let task = app.runtime.spawn(async move {
        let news = |news| report(&this, generation, news);
        match run(&this, &target, screen, parent, generation, &report).await {
            Ok(media) => {
                let mut state = lock(&this.remote.state);
                if state.generation == generation {
                    state.media = Some(media);
                    drop(state);
                    news(News::Live);
                } else {
                    drop(state);
                    this.runtime.spawn_blocking(move || media.stop());
                }
            }
            Err(error) => {
                tracing::warn!(target: "video", %error, "could not connect");
                news(News::Failed(error.to_string()));
            }
        }
    });
    app.remote.keep(generation, task.abort_handle());
    generation
}

async fn run(
    app: &Arc<App>,
    target: &Target,
    screen: Screen,
    parent: Window,
    generation: u64,
    report: &(impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static),
) -> Result<Arc<Media>, ConnectError> {
    report(app, generation, News::Step(Step::Contacting));
    // The one before has to be over, or the host would only resume it.
    let turn = app.remote.turn.clone().lock_owned().await;
    let settings = app.settings();
    let video = choices::fitted(target.video.unwrap_or(settings.video), target.info.as_ref());
    if let Some(agent) = &target.agent {
        prepare(agent, target.info.as_ref(), screen, &video).await?;
    }

    let ports = Ports::beside(target.info.as_ref().map_or(0, |i| i.sunshine_port));
    let streamer = app.tailnet.streamer(&target.host, ports).await.ok_or(ConnectError::NoTailnet)?;
    let client = client(app, &streamer, target.agent.as_ref(), &target.host).await?;
    let stock = target.agent.is_none();
    let (local_cursor, remote_cursor) = settings.cursors().shown(target.kvm, false);
    let options = LaunchOptions {
        app_id: app.remote.app.load(Ordering::Relaxed),
        width: video.width,
        height: video.height,
        fps: video.fps,
        show_cursor: (!stock).then_some(remote_cursor),
        extra: if stock && video.hdr { vec![("hdrMode".into(), "1".into())] } else { Vec::new() },
    };
    let pairing = app.remote.pairing.lock().await;
    let launched = negotiate(&client, target.agent.as_ref(), options, |step| report(app, generation, News::Step(step))).await?;
    drop(pairing);

    let (address, rtsp, forward) = app.tailnet.session(&target.host, &launched.session.rtsp_url).await.ok_or(ConnectError::NoTailnet)?;
    let request = Request {
        config: SessionConfig {
            address,
            app_version: launched.info.app_version,
            gfe_version: launched.info.gfe_version,
            rtsp_url: format!("rtsp://{rtsp}"),
            codec_support: launched.info.codec_modes.cast_signed(),
            formats: VideoFormats::empty(),
            width: video.width.try_into().unwrap_or(u16::MAX),
            height: video.height.try_into().unwrap_or(u16::MAX),
            fps: video.fps.try_into().unwrap_or(u16::MAX),
            bitrate_kbps: video.bitrate_kbps,
            key: launched.session.key,
            key_id: launched.session.key_id,
            playout_buffer: video.playout_buffer.into(),
        },
        parent,
        vsync: settings.sync_frames_to_display,
        smooth_gaps: video.smooth_gaps,
        muted: settings.audio_muted,
        swap_win_alt: settings.swap_win_alt,
        // Others are not told, and show theirs.
        remote_cursor: stock || remote_cursor,
        kvm: target.kvm,
        video,
        forward,
        turn,
    };
    let listener = {
        let (app, report) = (app.clone(), report.clone());
        move |event| match event {
            Event::Ended { error } => {
                tracing::info!(target: "video", error, "the host ended the stream");
                report(&app, generation, if error == 0 { News::Ended } else { News::Failed(ConnectError::Stopped.to_string()) });
            }
            event => tracing::debug!(target: "video", ?event, "stream"),
        }
    };
    let touched = {
        let (app, report) = (app.clone(), report.clone());
        move || report(&app, generation, News::Touched)
    };
    let started = tokio::task::spawn_blocking(move || Media::start(request, listener, touched)).await;
    let media = started.map_err(|_| ConnectError::Stopped)??;
    media.show_local_cursor(local_cursor);
    Ok(media)
}

/// What the machine can start. Nothing when this computer is not paired with
/// it and there is no agent to help with that.
pub async fn apps(app: &App, target: &Target) -> Vec<gamestream::App> {
    let ask = async {
        let ports = Ports::beside(target.info.as_ref().map_or(0, |i| i.sunshine_port));
        let streamer = app.tailnet.streamer(&target.host, ports).await?;
        let client = client(app, &streamer, target.agent.as_ref(), &target.host).await.ok()?;
        let _pairing = app.remote.pairing.lock().await;
        gamestream::offered(&client, target.agent.as_ref()).await.inspect_err(|error| tracing::info!(target: "video", %error, "no list of apps")).ok()
    };
    timeout(PREPARE, ask).await.ok().flatten().unwrap_or_default()
}

/// Gets the machine ready: the right screen, and a keyboard and a mouse.
async fn prepare(agent: &AgentClient, info: Option<&VideoInfo>, screen: Screen, video: &VideoPreferences) -> Result<(), ConnectError> {
    match screen {
        Screen::Virtual(display) => {
            agent.add_virtual_display(&VirtualDisplay { width: video.width, height: video.height, fps: video.fps, primary: display.primary, exclusive: display.exclusive }).await?;
            agent.select_monitor(&format!("virtual:{}x{}@{}", video.width, video.height, display.refresh.max(video.fps))).await?;
        }
        Screen::Physical if info.is_some_and(|i| choices::is_virtual(&i.device)) => {
            let monitors = agent.monitors().await?;
            agent.select_monitor(&choices::physical(&monitors).ok_or(ConnectError::NoScreen)?.path).await?;
        }
        Screen::Physical | Screen::Current => {}
    }
    // An agent without these still streams.
    // Starting the stream over leaves devices as the user has set them since.
    let input = async { if screen == Screen::Current { Ok(()) } else { connect_input(agent).await } };
    let (session, input) = tokio::join!(timeout(PREPARE, agent.begin_video_session()), timeout(PREPARE, input));
    if let Ok(Err(error)) = session {
        tracing::info!(target: "video", %error, "the agent was not told of the session");
    }
    if let Ok(Err(error)) = input {
        tracing::warn!(target: "input", %error, "keyboard and mouse were not connected");
    }
    Ok(())
}

/// The keyboard and mouse still missing. Adding any restarts all USB devices
/// of a KVM, so it is left alone while a drive is connected. Its network, which
/// may always be there, and its sound come back by themselves.
fn missing_input(info: &DeviceInfo) -> Vec<DeviceStart> {
    let has = |wanted: Kind| devices::find(info, wanted).is_some();
    let keyboard = has(Kind::Keyboard);
    // The pointer over the picture is put in places. One that is only moved
    // would not follow it.
    let mouse = devices::connected(info).any(|d| devices::kind(d) == Kind::Mouse && !devices::is_relative(d));
    let busy = info.mount_in_progress || devices::is_kvm(info) && ([Kind::Drive, Kind::Mtp, Kind::Other].into_iter().any(has) || pads::has_lone_pad(info));
    if keyboard && mouse || busy {
        return Vec::new();
    }
    vec![
        DeviceStart { device: "keyboard".into(), keyboard_mode: Some(true), ..Default::default() },
        DeviceStart { device: "mouse".into(), kind: "absolute".into(), display_count: Some(1), ..Default::default() },
    ]
}

async fn connect_input(agent: &AgentClient) -> Result<(), ApiError> {
    let missing = missing_input(&agent.device_info().await?);
    if missing.is_empty() { Ok(()) } else { agent.add_devices(&missing).await }
}

/// Stops the stream but stays with the machine.
pub fn halt(app: &App) {
    app.remote.next(app);
}

/// Leaves the machine and lets it put its screens back.
pub fn close(app: &Arc<App>) {
    app.remote.next(app);
    let Some(target) = lock(&app.remote.state).target.take() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        // After the stream itself, or the host counts a lost client.
        let _turn = app.remote.turn.lock().await;
        let quit = async {
            let ports = Ports::beside(target.info.as_ref().map_or(0, |i| i.sunshine_port));
            let streamer = app.tailnet.streamer(&target.host, ports).await?;
            let client = client(&app, &streamer, target.agent.as_ref(), &target.host).await.ok()?;
            client.quit().await.ok()
        };
        let _ = timeout(FAREWELL, quit).await;
        if let Some(agent) = &target.agent {
            let _ = timeout(FAREWELL, agent.end_video_session()).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::Device;

    use super::*;

    fn info(os: &str, kinds: &[&str]) -> DeviceInfo {
        let device = |kind: &&str| Device { kind: (*kind).into(), status: "connected".into(), ..Default::default() };
        DeviceInfo { agent_os: os.into(), devices: kinds.iter().map(device).collect(), ..Default::default() }
    }

    #[test]
    fn missing_input_is_connected_together() {
        let names = |i: &DeviceInfo| missing_input(i).into_iter().map(|d| d.device).collect::<Vec<_>>();
        assert_eq!(names(&info("windows", &[])), ["keyboard", "mouse"]);
        assert_eq!(names(&info("windows", &["keyboard:0", "mouse"])), ["keyboard", "mouse"], "a touchpad cannot be placed");
        assert!(names(&info("windows", &["keyboard", "absolute:1"])).is_empty());
    }

    #[test]
    fn a_kvm_gets_a_mouse_that_can_be_placed() {
        let kvm = |kinds: &[&str]| missing_input(&info("usbridge", kinds)).len();
        assert_eq!(kvm(&["keyboard", "mouse", "rndis:usbsetup"]), 2, "its own network is no reason to leave a mouse that does nothing");
        assert_eq!(kvm(&["keyboard", "mouse", "usbaudio:uac2"]), 2);
        assert_eq!(kvm(&["keyboard", "absolute", "rndis:usbsetup"]), 0);
    }

    #[test]
    fn a_kvm_with_a_drive_is_not_restarted() {
        for kind in ["local", "nbd", "mtp", "iso"] {
            assert!(missing_input(&info("USBridge OS", &["mouse", kind])).is_empty(), "{kind}");
        }
        assert_eq!(missing_input(&info("linux", &["iso"])).len(), 2, "a software agent has no USB to restart");
        assert!(missing_input(&DeviceInfo { mount_in_progress: true, ..info("linux", &[]) }).is_empty());
    }
}
