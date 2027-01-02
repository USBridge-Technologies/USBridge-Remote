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
pub mod pads;
mod prepare;
mod remote;
mod stream;
mod target;
pub mod touch;
pub mod uplink;
pub mod usb;
pub mod vision;

use media::MediaError;
use usbridge_core::{api::ApiError, gamestream::GameStreamError};

pub use prepare::{Screen, VirtualScreen};
pub use remote::Remote;
pub use stream::{News, close, halt, stream};
pub use target::{Target, apps, open};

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
