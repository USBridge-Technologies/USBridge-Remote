//! Starts the stream, and ends it.

#[cfg(not(target_arch = "wasm32"))]
mod gamestream;
#[cfg(not(target_arch = "wasm32"))]
use gamestream::{quit, run};
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web::{quit, run};

use std::{sync::Arc, time::Duration};

use usbridge_core::gamestream::Step;
use usbridge_rt::timeout;
use usbridge_stream::{Event, Window};

use super::{ConnectError, prepare::Screen, target::Target};
use crate::app::{App, lock};

const FAREWELL: Duration = Duration::from_millis(1500);

/// News of a session, for the screen.
#[derive(Debug)]
pub enum News {
    Step(Step),
    /// For the person at the machine to let a guest in.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Waiting,
    Live,
    Ended,
    Failed(String),
    Touched,
}

/// Starts the stream, or starts it over with other settings.
pub fn stream(app: &Arc<App>, target: Arc<Target>, screen: Screen, parent: Window, report: impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static) -> u64 {
    let generation = app.remote.next(app);
    lock(&app.remote.state).target = Some(target.clone());
    let this = app.clone();
    let task = app.runtime.spawn(async move {
        let news = |news| report(&this, generation, news);
        match run(&this, &target, screen, parent, generation, &report).await {
            Ok(media) => {
                let mut state = lock(&this.remote.state);
                if state.generation == generation {
                    state.media = Some(media);
                    drop(state);
                    news(News::Live);
                } else {
                    drop(state);
                    this.runtime.spawn_blocking(move || media.stop());
                }
            }
            Err(error) => {
                tracing::warn!(target: "video", %error, "could not connect");
                news(News::Failed(error.to_string()));
            }
        }
    });
    app.remote.keep(generation, task.abort_handle());
    generation
}

/// Hears how the stream ends.
fn listener(app: &Arc<App>, generation: u64, report: &(impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static)) -> impl Fn(Event) + Send + Sync + 'static {
    let (app, report) = (app.clone(), report.clone());
    move |event| match event {
        Event::Ended { error } => {
            tracing::info!(target: "video", error, "the host ended the stream");
            report(&app, generation, if error == 0 { News::Ended } else { News::Failed(ConnectError::Stopped.to_string()) });
        }
        event => tracing::debug!(target: "video", ?event, "stream"),
    }
}

/// Stops the stream but stays with the machine.
pub fn halt(app: &App) {
    app.remote.next(app);
}

/// Leaves the machine and lets it put its screens back.
pub fn close(app: &Arc<App>) {
    app.remote.next(app);
    let Some(target) = lock(&app.remote.state).target.take() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        // After the stream itself, or the host counts a lost client.
        let _turn = app.remote.turn.lock().await;
        let _ = timeout(FAREWELL, quit(&app, &target)).await;
        if let Some(agent) = &target.agent {
            let _ = timeout(FAREWELL, agent.end_video_session()).await;
        }
    });
}
