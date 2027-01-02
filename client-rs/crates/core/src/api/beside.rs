//! What of a clipboard is no text: pictures and files wait on the machine,
//! and an event says where.

use std::time::Duration;

use rand::RngCore;
use reqwest::{Method, StatusCode};
use usbridge_clipboard::{Content, Event};

use super::{AgentClient, ApiError};

/// For a large file over a slow network.
const TRANSFER: Duration = Duration::from_secs(600);

pub(super) fn refused(status: StatusCode) -> ApiError {
    match status {
        StatusCode::NOT_FOUND | StatusCode::NOT_IMPLEMENTED => ApiError::Unsupported,
        StatusCode::UNAUTHORIZED => ApiError::Unauthorized,
        _ => ApiError::Refused { status: status.as_u16(), message: format!("The agent answered HTTP {}.", status.as_u16()) },
    }
}

fn blob(id: &str) -> String {
    format!("/api/clipboard/blob/{id}")
}

impl AgentClient {
    /// The event that tells of this, after the machine has what goes beside it.
    pub async fn clipboard_event(&self, content: &Content) -> Result<Event, ApiError> {
        let mut id = [0; 16];
        rand::thread_rng().fill_bytes(&mut id);
        let id = hex::encode(id);
        let mut beside = None;
        let event = Event::of(content, |data| {
            beside = Some(data.into_owned());
            Ok::<_, ApiError>(id.clone())
        })?;
        if let Some(data) = beside {
            // Signed without the body: that is large.
            let request = self.signed(Method::PUT, &blob(&id), b"").timeout(TRANSFER);
            let status = self.fetch_within(request.header("Content-Type", "application/octet-stream").body(data), TRANSFER).await?.status;
            if !status.is_success() {
                return Err(refused(status));
            }
        }
        Ok(event)
    }

    /// What an event told of. `None` for what this client does not know, or
    /// what has more than `limit` bytes.
    pub async fn clipboard_content(&self, event: Event, limit: u64) -> Result<Option<Content>, ApiError> {
        let mut beside = Vec::new();
        if event.has_more() {
            // It names a place on the agent, and nothing else.
            if event.blob_id.is_empty() || !event.blob_id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(ApiError::Malformed("no place to fetch it from".into()));
            }
            if event.size > limit {
                return Ok(None);
            }
            let request = self.signed(Method::GET, &blob(&event.blob_id), b"").timeout(TRANSFER);
            match self.load(request, limit).await? {
                Some(data) => beside = data,
                None => return Ok(None),
            }
        }
        event.content(beside).map_err(|e| ApiError::Malformed(e.to_string()))
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn load(&self, request: reqwest::RequestBuilder, limit: u64) -> Result<Option<Vec<u8>>, ApiError> {
        let mut answer = request.send().await?;
        if !answer.status().is_success() {
            return Err(refused(answer.status()));
        }
        let mut all = Vec::new();
        while let Some(part) = answer.chunk().await? {
            all.extend_from_slice(&part);
            if all.len() as u64 > limit {
                return Ok(None);
            }
        }
        Ok(Some(all))
    }

    #[cfg(target_arch = "wasm32")]
    async fn load(&self, request: reqwest::RequestBuilder, limit: u64) -> Result<Option<Vec<u8>>, ApiError> {
        let answer = self.fetch_within(request, TRANSFER).await?;
        if !answer.status.is_success() {
            return Err(refused(answer.status));
        }
        Ok(Some(answer.body.to_vec()).filter(|all| all.len() as u64 <= limit))
    }
}
