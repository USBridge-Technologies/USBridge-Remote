//! The switch for AI assistants on this computer, in a page: it connects to the
//! bridge that the assistant starts, and again whenever that is gone.

use std::{sync::{Arc, Weak, atomic::{AtomicBool, Ordering}}, time::Duration};

use slint::ComponentHandle;
use usbridge_core::mcp_bridge;
use usbridge_rt::{AbortHandle, sleep};
use usbridge_stream::Channel;

use super::on;
use crate::{app::{App, lock}, ui::{AppWindow, Mcp}};

const FILE: &str = "mcp_bridge.json";
const AGAIN: Duration = Duration::from_secs(3);

/// Connects until it is dropped.
pub struct Bridge {
    work: AbortHandle,
    is_connected: Arc<AtomicBool>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.work.abort();
    }
}

fn token(app: &App) -> String {
    let saved: String = app.storage.load(FILE);
    if !saved.is_empty() {
        return saved;
    }
    let token = mcp_bridge::new_token();
    app.save(FILE, &token);
    token
}

fn show(app: &App, window: &AppWindow) {
    let bridge = lock(&app.mcp);
    let global = window.global::<Mcp>();
    global.set_running(bridge.is_some());
    global.set_waiting(bridge.as_ref().is_some_and(|b| !b.is_connected.load(Ordering::Relaxed)));
}

async fn work(app: Weak<App>, address: String, is_connected: Arc<AtomicBool>) {
    let tell = |connected| {
        is_connected.store(connected, Ordering::Relaxed);
        if let Some(app) = app.upgrade() {
            app.on_ui(|app, window| show(app, window));
        }
    };
    loop {
        if let Some(mut channel) = Channel::connect(&address).await {
            tell(true);
            tracing::info!(target: "mcp", "an assistant is connected");
            let (answers, mut ready) = tokio::sync::mpsc::unbounded_channel::<String>();
            loop {
                tokio::select! {
                    request = channel.next() => {
                        let Some(request) = request else { break };
                        // Aside, or a slow one would hold up the next.
                        let agent = app.upgrade().and_then(|app| app.remote.target()?.agent.clone());
                        let answers = answers.clone();
                        usbridge_rt::spawn(async move {
                            if let Some(answer) = mcp_bridge::answer(agent, request).await {
                                let _ = answers.send(answer);
                            }
                        });
                    }
                    Some(answer) = ready.recv() => if !channel.send(&answer) { break },
                }
            }
            tell(false);
        }
        sleep(AGAIN).await;
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    window.global::<Mcp>().set_config(mcp_bridge::config(&token(app)).into());
    show(app, window);
    on!(app, window, Mcp, on_copy, |app, w| super::copy(app, w.global::<Mcp>().get_config().into(), "Configuration copied"));
    on!(app, window, Mcp, on_toggle, |app, w| {
        let mut bridge = lock(&app.mcp);
        if bridge.take().is_none() {
            let is_connected = Arc::new(AtomicBool::new(false));
            let work = app.runtime.spawn(work(app.me(), mcp_bridge::address(&token(app)), is_connected.clone()));
            *bridge = Some(Bridge { work: work.abort_handle(), is_connected });
        }
        drop(bridge);
        show(app, w);
    });
}
