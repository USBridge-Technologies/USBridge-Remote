//! The sound clients hear: what the computer plays on one of its outputs.

use usbridge_agent_host::sound::{Output, Sound};

use crate::{Engine, engine::{EngineError, lock}, streamer::kind::Family};

type Result<T, E = EngineError> = std::result::Result<T, E>;

const KEY: &str = "audio_sink";

impl Engine {
    async fn ask_sound<T: Send + 'static>(&self, work: impl FnOnce(&dyn Sound) -> std::io::Result<T> + Send + 'static) -> std::io::Result<T> {
        let sound = self.sound.clone();
        tokio::task::spawn_blocking(move || work(&**lock(&sound))).await.map_err(std::io::Error::other)?
    }

    pub async fn sound_outputs(&self) -> Vec<Output> {
        self.ask_sound(|s| s.outputs()).await.unwrap_or_default()
    }

    /// The output clients hear, if it can be told.
    pub async fn sound_output(&self) -> Option<Output> {
        // On Windows streamers take whatever the main output is.
        let chosen = if cfg!(windows) { String::new() } else { self.streamer.setting(KEY) };
        let id = if chosen.is_empty() { self.ask_sound(|s| s.main()).await.ok().filter(|id| !id.is_empty())? } else { chosen };
        let known = self.sound_outputs().await.into_iter().find(|o| o.id == id);
        Some(known.unwrap_or_else(|| Output { name: id.clone(), id }))
    }

    /// Empty is whatever the main output is.
    pub async fn listen_to(&self, id: &str) -> Result<()> {
        if cfg!(windows) && !id.is_empty() {
            let id = id.to_owned();
            self.ask_sound(move |s| s.set_main(&id)).await.map_err(EngineError::Sound)?;
        }
        if self.streamer.set(&[(KEY, id)])? && self.streamer.running() {
            self.restart_streamer().await?;
        }
        Ok(())
    }

    pub(crate) async fn forget_missing_sound(&self) -> Result<()> {
        let chosen = self.streamer.setting(KEY);
        // Sunshine makes its own ones only while it runs.
        if self.streamer.kind().family() == Family::Punktfunk || chosen.is_empty() || chosen.starts_with("sink-sunshine-") {
            return Ok(());
        }
        let outputs = self.sound_outputs().await;
        if outputs.is_empty() || outputs.iter().any(|o| o.id == chosen) { Ok(()) } else { self.listen_to("").await }
    }
}
