//! What is known of the connection, whichever part of it runs.

use std::sync::{Arc, Mutex, atomic::AtomicU32};

use usbridge_rt::AbortHandle;

#[cfg(not(target_arch = "wasm32"))]
use {tokio::sync::OnceCell, usbridge_core::{gamestream::{GameStreamError, Identity, Pins}, storage::Storage}};

use super::{media::Media, target::Target};
use crate::app::{App, lock};

#[derive(Default)]
pub(super) struct State {
    /// Counts connections and restarts, so what an earlier one still reports
    /// is not taken for news of this one.
    pub(super) generation: u64,
    pub(super) task: Option<AbortHandle>,
    pub(super) target: Option<Arc<Target>>,
    pub(super) media: Option<Arc<Media>>,
}

#[derive(Default)]
pub struct Remote {
    pub(super) state: Mutex<State>,
    pub(super) turn: Arc<tokio::sync::Mutex<()>>,
    #[cfg(not(target_arch = "wasm32"))]
    /// A streamer pairs with one at a time.
    pub(super) pairing: tokio::sync::Mutex<()>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) identity: OnceCell<Arc<Identity>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pins: std::sync::OnceLock<Arc<Pins>>,
    /// The app to start, 0 for the desktop.
    pub app: AtomicU32,
}

impl Remote {
    pub fn media(&self) -> Option<Arc<Media>> {
        lock(&self.state).media.clone()
    }

    pub fn target(&self) -> Option<Arc<Target>> {
        lock(&self.state).target.clone()
    }

    pub fn is_current(&self, generation: u64) -> bool {
        lock(&self.state).generation == generation
    }

    /// Waits until the last stream is over at this end.
    pub(super) async fn idle(&self) {
        drop(self.turn.lock().await);
    }

    /// Ends what runs and starts counting anew.
    pub(super) fn next(&self, app: &App) -> u64 {
        let mut state = lock(&self.state);
        state.generation += 1;
        if let Some(task) = state.task.take() {
            task.abort();
            // A start it is in the middle of cannot be aborted, only told.
            usbridge_stream::interrupt();
        }
        if let Some(media) = state.media.take() {
            app.runtime.spawn_blocking(move || media.stop());
        }
        state.generation
    }

    pub(super) fn keep(&self, generation: u64, task: AbortHandle) {
        let mut state = lock(&self.state);
        if state.generation == generation {
            state.task = Some(task);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    /// The certificate all machines know this client by. Making a new one
    /// takes a moment.
    pub(super) async fn identity(&self, storage: &Storage) -> Result<Arc<Identity>, GameStreamError> {
        let load = || async {
            let folder = Identity::shared_dir().unwrap_or_else(|| storage.path("moonlight"));
            let made = usbridge_rt::spawn_blocking(move || Identity::load_or_create(&folder)).await;
            made.map_err(|e| GameStreamError::Identity(e.to_string()))?.map(Arc::new)
        };
        self.identity.get_or_try_init(load).await.cloned()
    }
}
