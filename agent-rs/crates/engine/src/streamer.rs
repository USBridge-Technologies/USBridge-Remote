//! The streamer: a program of its own that captures the screen. The agent
//! only starts it, sets it up and asks it things.

#[derive(Debug, thiserror::Error)]
pub enum StreamerError {
    #[error("no streamer is running")]
    NotRunning,
}

/// No streamer is looked after yet.
#[derive(Debug, Default)]
pub struct Streamer;

impl Streamer {
    pub fn name(&self) -> &'static str {
        ""
    }
    /// Someone's picture is being sent.
    pub fn in_session(&self) -> bool {
        false
    }
    /// Cuts a guest's stream.
    pub fn kick(&self, _share: &str) {}
    pub fn takes_raw_pen(&self) -> bool {
        false
    }
    /// The PIN a Moonlight client shows while it pairs.
    pub async fn submit_pin(&self, _pin: &str) -> Result<(), StreamerError> {
        Err(StreamerError::NotRunning)
    }
    /// Forgets a client by the fingerprint of its certificate.
    pub async fn unpair(&self, _fingerprint: &str) -> Result<(), StreamerError> {
        Err(StreamerError::NotRunning)
    }
}
