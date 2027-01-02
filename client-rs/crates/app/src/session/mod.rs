//! One connection to one machine, from finding it to closing it. What the
//! user sees of it is in `pages::session`.

pub mod bench;
pub mod choices;
pub mod clipboard;
pub mod controls;
mod frame;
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
pub mod touchpad;
pub mod uplink;
pub mod usb;
mod view;
#[cfg(not(target_arch = "wasm32"))]
pub mod vision;

use media::MediaError;
use usbridge_core::{api::ApiError, gamestream::GameStreamError};

pub use prepare::{Screen, VirtualScreen};
pub use remote::Remote;
pub use stream::{News, close, halt, stream};
#[cfg(target_arch = "wasm32")]
pub use target::open_as_guest;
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
    #[cfg(target_arch = "wasm32")]
    #[error("A browser needs the USBridge agent on the machine.")]
    NeedsAgent,
    #[cfg(target_arch = "wasm32")]
    #[error("Browsers get a picture from the USBridge Streamer only. Choose it on the machine, or use the app.")]
    NoBrowsers,
    #[error("The stream stopped unexpectedly.")]
    Stopped,
}
