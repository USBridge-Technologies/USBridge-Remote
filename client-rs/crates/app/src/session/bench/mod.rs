//! Runs the streamers of a machine one after the other and records each with
//! the same moving picture.

#[cfg(not(target_arch = "wasm32"))]
mod measure;
#[cfg(not(target_arch = "wasm32"))]
pub use measure::run;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
pub use web::run;

use std::{sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};

use tokio::sync::Notify;
use usbridge_core::settings::VideoPreferences;

use super::News;
use crate::app::App;

pub struct Plan {
    pub streamers: Vec<String>,
    pub video: VideoPreferences,
    pub window: Duration,
}

/// Lets a benchmark be ended early.
#[derive(Default)]
pub struct Stop {
    asked: Notify,
    /// The session is over, too, and not to come back.
    left: AtomicBool,
}

impl Stop {
    pub fn ask(&self, left: bool) {
        self.left.fetch_or(left, Ordering::Relaxed);
        self.asked.notify_one();
    }

    pub fn has_left(&self) -> bool {
        self.left.load(Ordering::Relaxed)
    }
}

/// What the screen is told: a step in words, or news of the stream.
pub trait Audience: Clone + Send + Sync + 'static {
    fn step(&self, app: &Arc<App>, text: String);
    fn news(&self, app: &Arc<App>, generation: u64, news: News);
}
