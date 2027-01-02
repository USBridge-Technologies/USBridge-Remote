//! The GameStream (Moonlight) HTTP side: identity, pairing, app list, launch.
//! The media session itself is moonlight-common-c. A browser has neither, and
//! only the words for it.

#[cfg(not(target_arch = "wasm32"))]
mod client;
#[cfg(not(target_arch = "wasm32"))]
mod identity;
#[cfg(not(target_arch = "wasm32"))]
mod negotiate;
#[cfg(not(target_arch = "wasm32"))]
mod pairing;
#[cfg(not(target_arch = "wasm32"))]
mod pins;

#[cfg(not(target_arch = "wasm32"))]
pub use client::{GameStreamClient, LaunchOptions, Ports, ServerInfo, Session};
#[cfg(not(target_arch = "wasm32"))]
pub use identity::Identity;
#[cfg(not(target_arch = "wasm32"))]
pub use negotiate::{Negotiated, negotiate, offered};
#[cfg(not(target_arch = "wasm32"))]
pub use pairing::generate_pin;
#[cfg(not(target_arch = "wasm32"))]
pub use pins::{Machine, Pins};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub id: u32,
    pub title: String,
    pub hdr: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Contacting,
    Pairing,
    /// The agent could not hand the PIN over: someone types it on the host.
    EnterPin(String),
    Launching,
}

/// The chosen app while the host has it, else "Desktop", else the first.
pub fn pick(apps: &[App], chosen: Option<u32>) -> Option<&App> {
    apps.iter()
        .find(|a| Some(a.id) == chosen)
        .or_else(|| apps.iter().find(|a| a.title == "Desktop"))
        .or_else(|| apps.first())
}

#[derive(Debug, thiserror::Error)]
pub enum GameStreamError {
    #[error("The streamer cannot be reached: {0}")]
    Unreachable(String),
    #[error("The streamer sent an answer this client cannot read.")]
    Malformed,
    #[error("This client is not paired with the streamer.")]
    NotPaired,
    #[error("Another streamer answers than the one this client has paired with.")]
    Stranger,
    #[error("Pairing failed: {0}")]
    Pairing(&'static str),
    #[error("The streamer refused: {0}")]
    Refused(String),
    #[error("This client's streaming certificate is unusable: {0}")]
    Identity(String),
}
