//! Finds the machine and its streamer.

#[cfg(not(target_arch = "wasm32"))]
mod streamer;
#[cfg(not(target_arch = "wasm32"))]
pub use streamer::apps;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use streamer::dial;

use std::sync::Arc;

use tokio::sync::OnceCell;
use usbridge_core::{api::{AgentClient, ApiError, types::VideoInfo}, connection::SavedConnection, route::Router, settings::VideoPreferences};

use super::ConnectError;
use crate::{app::{App, lock}, host::devices};

/// The machine a session is with.
pub struct Target {
    pub host: String,
    /// `None` for a GameStream host without an agent.
    pub agent: Option<AgentClient>,
    pub info: Option<VideoInfo>,
    /// It has one picture only: that of the computer it is plugged into.
    pub kvm: bool,
    /// By which the USBridge server knows it; empty if it is not known here.
    pub hw_id: String,
    /// Somebody else's, who has invited the user.
    pub guest: bool,
    /// In place of what the settings say.
    pub video: Option<VideoPreferences>,
    pub(super) places_on_desktop: OnceCell<bool>,
}

impl Target {
    /// Nothing but a stream reaches it.
    pub fn is_distant(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        return self.agent.as_ref().is_some_and(AgentClient::is_distant);
        #[cfg(not(target_arch = "wasm32"))]
        false
    }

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
        Ok(Self { host: self.host.clone(), agent: self.agent.clone(), info, kvm: self.kvm, hw_id: self.hw_id.clone(), guest: self.guest, video, places_on_desktop: self.places_on_desktop.clone() })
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

/// The machine of an invitation, which needs no looking for.
#[cfg(target_arch = "wasm32")]
pub fn open_as_guest(app: &Arc<App>, guest: Arc<usbridge_core::invitation::Guest>) -> (u64, Arc<Target>) {
    let generation = app.remote.next(app);
    let target = Arc::new(Target {
        host: guest.device_name(),
        hw_id: guest.hw_id(),
        agent: Some(AgentClient::of_guest(guest)),
        info: None,
        kvm: false,
        guest: true,
        video: None,
        places_on_desktop: OnceCell::new(),
    });
    lock(&app.remote.state).target = Some(target.clone());
    (generation, target)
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
        #[cfg(not(target_arch = "wasm32"))]
        Err(error @ (ApiError::Unsupported | ApiError::Unreachable(_) | ApiError::Malformed(_))) => {
            tracing::info!(target: "video", %error, "no agent, trying the streamer itself");
            // Of the two reasons, the agent's is the one to act on.
            if !streamer::answers(app, &host).await? {
                return Err(error.into());
            }
            (None, None)
        }
        // A stream may still get there, with the help of the USBridge server.
        #[cfg(target_arch = "wasm32")]
        Err(ApiError::Unreachable(error)) if !connection.hw_id.is_empty() => {
            tracing::info!(target: "video", error, "not reached by this page itself");
            agent.set_way(usbridge_core::api::Way::Distant);
            (Some(agent), None)
        }
        Err(error) => return Err(error.into()),
    };
    Ok(Target { host, agent, info, kvm, hw_id: connection.hw_id, guest: false, video: None, places_on_desktop: OnceCell::new() })
}

/// There is only the desktop.
#[cfg(target_arch = "wasm32")]
pub async fn apps(_: &App, _: &Target) -> Vec<usbridge_core::gamestream::App> {
    Vec::new()
}
