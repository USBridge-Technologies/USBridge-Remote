//! The engine beside the window: a computer without the service still needs
//! one, and it works as long as the window or its icon is there.

use std::{io, path::{Path, PathBuf}, sync::Arc, time::Duration};

use tokio::{sync::watch, time::{sleep, timeout}};
use usbridge_agent_admin::transport;
use usbridge_agent_engine::{Engine, engine::EngineError};

use crate::app::App;

const LOOK: Duration = Duration::from_secs(1);
/// An engine that was told to make room must not take it again itself.
const MAKE_ROOM: Duration = Duration::from_secs(10);

/// Until it ends by itself, or `end` says so. It puts things in order first.
pub async fn work(engine: Arc<Engine>, socket: &Path, end: impl Future<Output = ()>) -> io::Result<()> {
    let run = engine.clone().run(socket);
    tokio::pin!(run);
    tokio::select! {
        result = &mut run => return result,
        () = end => engine.stop(),
    }
    run.await
}

async fn answers(socket: &Path) -> bool {
    timeout(LOOK, transport::connect(socket)).await.is_ok_and(|c| c.is_ok())
}

async fn over(quit: &mut watch::Receiver<bool>) {
    // Nobody left to say it is as good as said.
    let _ = quit.wait_for(|quit| *quit).await;
}

/// Runs an engine whenever there is no other and `served`, the service, is not
/// there to do it. Returns when the window ends,
/// or with what to start instead when a new version is there.
pub async fn look_after(app: Arc<App>, socket: PathBuf, mut quit: watch::Receiver<bool>, served: impl Fn() -> bool, open: impl Fn() -> Result<Arc<Engine>, EngineError>) -> Option<PathBuf> {
    loop {
        let mut pause = LOOK;
        if !served() && !answers(&socket).await {
            match open() {
                Ok(engine) => {
                    app.set_trouble(None);
                    if let Err(error) = work(engine.clone(), &socket, over(&mut quit.clone())).await {
                        app.set_trouble(Some(error.to_string()));
                    }
                    if engine.successor().is_some() {
                        return engine.successor();
                    }
                    pause = MAKE_ROOM;
                }
                // Another one is about to answer, or about to end.
                Err(EngineError::Busy) => {}
                Err(error) => app.set_trouble(Some(error.to_string())),
            }
        }
        tokio::select! {
            () = over(&mut quit) => return None,
            () = sleep(pause) => {}
        }
    }
}
