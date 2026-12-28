//! The GameStream (Moonlight) HTTP side: identity, pairing, app list, launch.
//! The media session itself is moonlight-common-c.

mod client;
mod identity;
mod negotiate;
mod pairing;
mod pins;

pub use client::{App, GameStreamClient, LaunchOptions, Ports, ServerInfo, Session};
pub use identity::Identity;
pub use negotiate::{Negotiated, Step, negotiate, offered, pick};
pub use pairing::generate_pin;
pub use pins::{Machine, Pins};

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
