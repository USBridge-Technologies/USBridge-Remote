//! What the agent does to the computer it runs on, and what it sees there.
//! Nothing here knows of clients, guests or the network.

pub mod about;
pub mod input;
pub mod load;
#[cfg(windows)]
mod pixels;
pub mod screens;
pub mod sound;
pub mod stats;
