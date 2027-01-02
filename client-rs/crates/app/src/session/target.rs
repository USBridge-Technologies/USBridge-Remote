//! Finds the machine and its streamer.

use std::sync::Arc;

use tokio::{sync::OnceCell, time::timeout};
use usbridge_core::{api::{AgentClient, ApiError, types::VideoInfo}, connection::SavedConnection, gamestream::{self, GameStreamClient, GameStreamError, Machine, Pins, Ports}, route::Router, settings::VideoPreferences};

use super::{ConnectError, prepare::PREPARE};
use crate::{app::{App, lock}, host::devices, tailnet::Streamer};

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
    pub(super) places_on_desktop: OnceCell<bool>,
}

impl Target {
    /// Whether the mouse is placed on the desktop alone, without the black
    /// bars the stream may have around it.
    pub(super) async fn places_on_desktop(&self) -> bool {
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

/// The streamer of a machine that was found.
pub(super) async fn dial(app: &App, target: &Target) -> Result<GameStreamClient, ConnectError> {
    let ports = Ports::beside(target.info.as_ref().map_or(0, |i| i.sunshine_port));
    let streamer = app.tailnet.streamer(&target.host, ports).await.ok_or(ConnectError::NoTailnet)?;
    Ok(client(app, &streamer, target.agent.as_ref(), &target.host).await?)
}

/// Talks to that machine's streamer and to no other.
pub(super) async fn client(app: &App, streamer: &Streamer, agent: Option<&AgentClient>, host: &str) -> Result<GameStreamClient, GameStreamError> {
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

/// What the machine can start. Nothing when this computer is not paired with
/// it and there is no agent to help with that.
pub async fn apps(app: &App, target: &Target) -> Vec<gamestream::App> {
    let ask = async {
        let client = dial(app, target).await.ok()?;
        let _pairing = app.remote.pairing.lock().await;
        gamestream::offered(&client, target.agent.as_ref()).await.inspect_err(|error| tracing::info!(target: "video", %error, "no list of apps")).ok()
    };
    timeout(PREPARE, ask).await.ok().flatten().unwrap_or_default()
}
