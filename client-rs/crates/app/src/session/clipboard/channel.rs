//! The machine's clipboard through the stream, as a page cannot open the
//! connection that the app has. Text only.

use std::sync::{Arc, Weak};

use usbridge_clipboard::{Content, Event};
use usbridge_core::api::ApiError;
use usbridge_stream::Channel;

use crate::{app::App, session::media::Media};

const LABEL: &str = "clipboard-sync";

/// Where a line comes from: whatever stream there is now.
pub struct Machine(Weak<App>);

impl Machine {
    pub fn of(app: &Arc<App>) -> Option<Self> {
        Some(Self(app.me()))
    }

    pub async fn clipboard(&self) -> Result<ClipboardLine, ApiError> {
        let lost = || ApiError::Unreachable("there is no stream".into());
        let opening = {
            let media: Arc<Media> = self.0.upgrade().and_then(|app| app.remote.media()).ok_or_else(lost)?;
            media.channel(LABEL)
        };
        opening.await.map(ClipboardLine).ok_or(ApiError::Unsupported)
    }
}

pub struct ClipboardLine(Channel);

impl ClipboardLine {
    /// `None` once the connection is over.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            match serde_json::from_str(&self.0.next().await?) {
                Ok(event) => return Some(event),
                Err(error) => tracing::debug!(target: "clipboard", %error, "not understood"),
            }
        }
    }

    pub async fn send(&mut self, event: &Event) -> Result<(), ApiError> {
        let text = serde_json::to_string(event).expect("plain data");
        self.0.send(&text).then_some(()).ok_or_else(|| ApiError::Unreachable("the channel is closed".into()))
    }

    /// Returns the hash the machine knows it by.
    pub async fn put(&mut self, content: &Content) -> Result<String, ApiError> {
        let event = Event::of(content, |_| Err(ApiError::Unsupported))?;
        self.send(&event).await?;
        Ok(event.hash)
    }

    /// `None` for pictures and files.
    pub async fn get(&self, event: Event, _limit: u64) -> Result<Option<Content>, ApiError> {
        if event.has_more() {
            return Ok(None);
        }
        event.content(Vec::new()).map_err(|e| ApiError::Malformed(e.to_string()))
    }
}
