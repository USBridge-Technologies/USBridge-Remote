//! The machine's clipboard through the stream, as a page cannot open the
//! connection that the app has. Pictures and files go beside it, as there.

use std::sync::{Arc, Weak};

use usbridge_clipboard::{Content, Event};
use usbridge_core::api::{AgentClient, ApiError};
use usbridge_stream::Channel;

use crate::{app::App, session::media::Media};

const LABEL: &str = "clipboard-sync";
/// More goes through no channel in one piece.
const LARGEST: usize = 65_535;

/// Where a line comes from: whatever stream there is now.
pub struct Machine(Weak<App>);

impl Machine {
    pub fn of(app: &Arc<App>) -> Option<Self> {
        Some(Self(app.me()))
    }

    pub async fn clipboard(&self) -> Result<ClipboardLine, ApiError> {
        let lost = || ApiError::Unreachable("there is no stream".into());
        let (agent, opening) = {
            let app = self.0.upgrade().ok_or_else(lost)?;
            let media: Arc<Media> = app.remote.media().ok_or_else(lost)?;
            (app.remote.target().and_then(|t| t.agent.clone()).ok_or_else(lost)?, media.channel(LABEL))
        };
        let channel = opening.await.ok_or(ApiError::Unsupported)?;
        Ok(ClipboardLine { agent, channel })
    }
}

pub struct ClipboardLine {
    agent: AgentClient,
    channel: Channel,
}

impl ClipboardLine {
    /// `None` once the connection is over.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            match serde_json::from_str(&self.channel.next().await?) {
                Ok(event) => return Some(event),
                Err(error) => tracing::debug!(target: "clipboard", %error, "not understood"),
            }
        }
    }

    pub async fn send(&mut self, event: &Event) -> Result<(), ApiError> {
        let text = serde_json::to_string(event).expect("plain data");
        if text.len() > LARGEST {
            return Err(ApiError::Refused { status: 413, message: "The text is too long for the machine's clipboard.".into() });
        }
        self.channel.send(&text).then_some(()).ok_or_else(|| ApiError::Unreachable("the channel is closed".into()))
    }

    /// Returns the hash the machine knows it by.
    pub async fn put(&mut self, content: &Content) -> Result<String, ApiError> {
        let event = self.agent.clipboard_event(content).await?;
        self.send(&event).await?;
        Ok(event.hash)
    }

    pub async fn get(&self, event: Event, limit: u64) -> Result<Option<Content>, ApiError> {
        self.agent.clipboard_content(event, limit).await
    }
}
