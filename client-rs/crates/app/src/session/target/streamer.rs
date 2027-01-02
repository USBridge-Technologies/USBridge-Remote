//! Talks GameStream to the streamer of a machine.

use std::ops::Deref;

use usbridge_core::{api::AgentClient, gamestream::{self, GameStreamClient, GameStreamError, Machine, Pins, Ports}};
use usbridge_rt::timeout;

use super::Target;
use crate::{app::App, session::{ConnectError, prepare::PREPARE}, tailnet::Streamer};

/// Talks to a streamer, and keeps the way there open: on a tailnet that is
/// ports of our own, which close with it.
pub(in crate::session) struct Dialed {
    client: GameStreamClient,
    _way: Streamer,
}

impl Deref for Dialed {
    type Target = GameStreamClient;

    fn deref(&self) -> &GameStreamClient {
        &self.client
    }
}

/// The streamer of a machine that was found.
pub(in crate::session) async fn dial(app: &App, target: &Target) -> Result<Dialed, ConnectError> {
    let ports = Ports::beside(target.info.as_ref().map_or(0, |i| i.sunshine_port));
    let streamer = app.tailnet.streamer(&target.host, ports).await.ok_or(ConnectError::NoTailnet)?;
    let client = client(app, &streamer, target.agent.as_ref(), &target.host).await?;
    if let Some(agent) = target.agent.clone() {
        let identity = app.remote.identity(&app.storage).await?;
        usbridge_rt::spawn(async move {
            if let Err(error) = agent.introduce(&identity.fingerprint()).await {
                tracing::debug!(target: "video", %error, "the machine does not know this device's name");
            }
        });
    }
    Ok(Dialed { client, _way: streamer })
}

/// Talks to that machine's streamer and to no other.
async fn client(app: &App, streamer: &Streamer, agent: Option<&AgentClient>, host: &str) -> Result<GameStreamClient, GameStreamError> {
    let pins = app.remote.pins.get_or_init(|| Pins::load(app.storage.clone())).clone();
    GameStreamClient::new(&streamer.host, streamer.ports, app.remote.identity(&app.storage).await?, Machine::new(pins, agent, host))
}

/// Whether there is one without an agent.
pub(super) async fn answers(app: &App, host: &str) -> Result<bool, ConnectError> {
    let streamer = app.tailnet.streamer(host, Ports::default()).await.ok_or(ConnectError::NoTailnet)?;
    Ok(client(app, &streamer, None, host).await?.server_info().await.is_ok())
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
