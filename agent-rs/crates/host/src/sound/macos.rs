//! macOS: the streamer always takes the sound of the whole system.

use std::io;

use super::{Output, Sound};

#[derive(Default)]
pub struct System {}

impl Sound for System {
    fn outputs(&self) -> io::Result<Vec<Output>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn main(&self) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn set_main(&self, _: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
