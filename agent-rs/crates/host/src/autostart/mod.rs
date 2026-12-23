//! Lets the agent start with the computer, before anybody logs in where the
//! system can do that.

use std::{env, io, path::PathBuf, sync::{Mutex, PoisonError}};

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Off,
    On,
    /// It is on, but counts only from the next start of the computer.
    Later,
}

/// Asks the system, and sometimes the user, so all of it may take a while.
pub trait Autostart: Send + Sync {
    fn state(&self) -> State;
    fn set(&self, on: bool) -> io::Result<()>;
    /// Where the system keeps it, for people who want to look.
    fn place(&self) -> String;
}

pub struct System;

impl Autostart for System {
    fn state(&self) -> State {
        platform::state()
    }

    fn set(&self, on: bool) -> io::Result<()> {
        platform::set(on)?;
        if (self.state() != State::Off) == on { Ok(()) } else { Err(io::Error::other("the system did not keep it")) }
    }

    fn place(&self) -> String {
        platform::place()
    }
}

/// For an agent beside the one the system starts.
pub struct Never;

impl Autostart for Never {
    fn state(&self) -> State {
        State::Off
    }

    fn set(&self, on: bool) -> io::Result<()> {
        if on { Err(io::Error::other("this agent works beside another one, which the system starts")) } else { Ok(()) }
    }

    fn place(&self) -> String {
        String::new()
    }
}

/// Remembers it, for tests.
#[derive(Default)]
pub struct Pretend(Mutex<State>);

impl Autostart for Pretend {
    fn state(&self) -> State {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, on: bool) -> io::Result<()> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = if on { State::On } else { State::Off };
        Ok(())
    }

    fn place(&self) -> String {
        "nowhere".into()
    }
}

/// What to start: an AppImage runs from a place that is gone the next time.
#[cfg_attr(windows, allow(dead_code))]
fn program() -> io::Result<PathBuf> {
    env::var_os("APPIMAGE").filter(|p| !p.is_empty()).map_or_else(env::current_exe, |p| Ok(p.into()))
}
