//! Sees to it that the streamer the owner wants is here, and is the newest.

use std::{collections::HashMap, sync::{Arc, Mutex}, time::{Duration, Instant}};

use tokio::sync::Notify;

use crate::{Engine, account::own_words, cloud::{self, CloudError, Release}, config::Config, download::{self, DownloadError}, engine::{EngineError, lock}, streamer::{StreamerError, kind::Kind}};

const LOOK: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// Somebody was looking at the screen.
const LATER: Duration = Duration::from_secs(15 * 60);
const OWN_UPDATE: Duration = Duration::from_secs(60 * 60);
const UPDATE: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, thiserror::Error)]
pub enum SupplyError {
    #[error("the USBridge Streamer needs a license, and the server gave none yet")]
    NoLicense,
    #[error("somebody is watching the screen")]
    InUse,
    #[error("{0} is not installed")]
    NotHere(&'static str),
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error("the update could not replace the old version: {0}")]
    Install(#[from] std::io::Error),
}

#[derive(Debug, Clone, Default)]
pub struct State {
    /// On its way for the first time.
    pub getting: Option<Kind>,
    pub updating: Option<Kind>,
    /// From 0 to 1; negative while nobody knows.
    pub progress: f64,
    pub trouble: String,
    /// A version of the USBridge Streamer the owner is asked about.
    pub offered: String,
}

#[derive(Default)]
pub struct Supply {
    state: Mutex<State>,
    /// Whoever brings or chooses a streamer holds this until it is done.
    pub work: tokio::sync::Mutex<()>,
    wake: Notify,
}

impl Supply {
    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    /// Something changed: look again now.
    pub fn look(&self) {
        self.wake.notify_one();
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Why {
    Missing,
    /// The owner asked for it, so it may interrupt a stream.
    Asked,
    ByItself,
}

/// `v1.2.3`, perhaps with something before it.
fn version(text: &str) -> Option<[u32; 3]> {
    let text = text.trim();
    let mut parts = text.rsplit_once('v').map_or(text, |(_, rest)| rest).split('.').map(str::parse);
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(Ok(a)), Some(Ok(b)), Some(Ok(c)), None) => Some([a, b, c]),
        _ => None,
    }
}

/// The USBridge Streamer never goes back to an older version. Of the others
/// the newest release is right whatever its number.
fn is_update(kind: Kind, new: &str, here: &str) -> bool {
    !new.is_empty() && new != here && (kind != Kind::Usbridge || version(new).zip(version(here)).is_none_or(|(new, here)| new > here))
}

fn wanted(config: &Config) -> Kind {
    Kind::parse(&config.preferred_backend).unwrap_or(Kind::Usbridge)
}

impl Engine {
    pub(crate) async fn look_after_supply(&self) {
        let mut due: HashMap<Kind, Instant> = HashMap::new();
        let mut next_try = Instant::now();
        loop {
            // Whoever holds it does the same or something the owner asked for.
            if let Ok(_work) = self.supply.work.try_lock() {
                if Instant::now() >= next_try && !self.have_the_wanted_one().await {
                    next_try = Instant::now() + AGAIN;
                }
                for kind in Kind::ALL {
                    if !self.streamer.places.is_downloaded(kind) || due.get(&kind).is_some_and(|at| Instant::now() < *at) {
                        continue;
                    }
                    let pause = match self.bring(kind, Why::ByItself).await {
                        Err(SupplyError::InUse) => LATER,
                        Err(SupplyError::NoLicense) => AGAIN,
                        _ if kind == Kind::Usbridge => OWN_UPDATE,
                        _ => UPDATE,
                    };
                    due.insert(kind, Instant::now() + pause);
                }
            }
            tokio::select! {
                () = tokio::time::sleep(LOOK) => {}
                () = self.supply.wake.notified() => next_try = Instant::now(),
            }
        }
    }

    /// Tells if there is nothing left to try soon. `work` has to be held.
    async fn have_the_wanted_one(&self) -> bool {
        let wanted = wanted(&self.config());
        let places = &self.streamer.places;
        let mut take = wanted;
        let mut whole = true;
        if places.program(wanted).is_none() {
            match self.bring(wanted, Why::Missing).await {
                Ok(()) => {}
                // It comes in a moment, unless the server has said no.
                Err(SupplyError::NoLicense) if !self.license_was_asked() => return true,
                Err(_) => {
                    whole = false;
                    take = self.streamer.kind();
                    if places.program(take).is_none() {
                        take = Kind::Sunshine;
                        if places.program(take).is_none() && self.bring(take, Why::Missing).await.is_err() {
                            return false;
                        }
                    }
                }
            }
        }
        if take != self.streamer.kind() && !self.streamer.in_session() {
            tracing::info!(target: "streamer", kind = take.id(), "taking this one");
            if let Err(error) = self.streamer.switch(take, &self.config()).await {
                tracing::warn!(target: "streamer", %error, "the streamer does not work yet");
                whole = false;
            }
            self.unpair_who_cannot_be_limited().await;
        }
        whole
    }

    /// `work` has to be held.
    pub(crate) async fn bring_if_missing(&self, kind: Kind) -> Result<(), SupplyError> {
        if self.streamer.places.program(kind).is_some() { Ok(()) } else { self.bring(kind, Why::Missing).await }
    }

    /// Gets a streamer the window waits for. It asks later how it went.
    pub fn download_streamer(self: &Arc<Self>, kind: Kind) {
        let engine = self.clone();
        lock(&self.supply.state).getting = Some(kind);
        tokio::spawn(async move {
            let _work = engine.supply.work.lock().await;
            if engine.bring_if_missing(kind).await.is_ok() {
                engine.supply.look();
            }
            lock(&engine.supply.state).getting = None;
        });
    }

    pub fn update_streamer(self: &Arc<Self>, kind: Kind) {
        let engine = self.clone();
        lock(&self.supply.state).updating = Some(kind);
        tokio::spawn(async move {
            let _work = engine.supply.work.lock().await;
            let _ = engine.bring(kind, Why::Asked).await;
        });
    }

    /// `work` has to be held.
    async fn bring(&self, kind: Kind, why: Why) -> Result<(), SupplyError> {
        {
            let mut state = lock(&self.supply.state);
            (state.getting, state.updating) = if why == Why::Missing { (Some(kind), None) } else { (None, Some(kind)) };
            state.progress = -1.0;
            if why != Why::ByItself {
                state.trouble.clear();
            }
        }
        let result = self.fetch(kind, why).await;
        let mut state = lock(&self.supply.state);
        (state.getting, state.updating) = (None, None);
        if let Err(error) = &result {
            tracing::warn!(target: "streamer", kind = kind.id(), %error, "not up to date");
            if why != Why::ByItself {
                state.trouble = error.to_string();
            }
        }
        result
    }

    async fn fetch(&self, kind: Kind, why: Why) -> Result<(), SupplyError> {
        let config = self.config();
        let places = &self.streamer.places;
        if why == Why::Asked && !places.is_downloaded(kind) {
            return Err(SupplyError::NotHere(kind.title()));
        }
        let license = if kind == Kind::Usbridge { self.license_token().ok_or(SupplyError::NoLicense)? } else { String::new() };
        let release = self.cloud.newest(kind, config.test_channel(kind.id()), &license).await?;
        if why != Why::Missing && !is_update(kind, &release.version, &places.version(kind)) && !self.lacks_signature(&release) {
            if kind == Kind::Usbridge {
                lock(&self.supply.state).offered.clear();
            }
            return Ok(());
        }
        if why == Why::ByItself {
            if kind == Kind::Usbridge && !config.auto_update() {
                lock(&self.supply.state).offered = release.version;
                return Ok(());
            }
            if self.is_watched(kind) {
                return Err(SupplyError::InUse);
            }
        }
        let version = release.version.clone();
        let ready = download::prepare(&self.cloud, release, places, |done| lock(&self.supply.state).progress = done).await?;
        // Somebody may have come while it was on its way.
        if why == Why::ByItself && self.is_watched(kind) {
            return Err(SupplyError::InUse);
        }
        self.streamer.replace(kind, &config, move || ready.install()).await?;
        tracing::info!(target: "streamer", kind = kind.id(), version, "is here");
        if kind == Kind::Usbridge {
            lock(&self.supply.state).offered.clear();
        }
        Ok(())
    }

    fn is_watched(&self, kind: Kind) -> bool {
        self.streamer.kind() == kind && self.streamer.in_session()
    }

    /// Without it the USBridge Streamer cannot see the screen on Linux.
    fn lacks_signature(&self, release: &Release) -> bool {
        cfg!(target_os = "linux") && release.kind == Kind::Usbridge && release.signed.is_some() && !self.streamer.places.downloaded(release.kind).join("release/manifest.json.sig").is_file()
    }

    pub fn set_auto_update(&self, on: bool) -> Result<(), EngineError> {
        self.change(|c| {
            c.streamer_auto_update = Some(on);
            if on {
                c.streamer_update_snoozed.clear();
            }
        })?;
        Ok(())
    }

    /// Not to be asked about this version again.
    pub fn snooze_update(&self, version: &str) -> Result<(), EngineError> {
        self.change(|c| c.streamer_update_snoozed = version.trim().to_owned()).map(drop)
    }

    /// The reasons why there is no streamer, the most telling one first.
    pub(crate) fn trouble(&self) -> String {
        [self.supply.state().trouble, self.license_trouble(), self.streamer.trouble()].into_iter().find(|t| !t.is_empty()).map(|t| own_words(&t)).unwrap_or_default()
    }
}

/// There is a build of it for this computer.
pub fn can_download(kind: Kind) -> bool {
    cloud::asset(kind).is_some()
}

impl From<SupplyError> for StreamerError {
    fn from(error: SupplyError) -> Self {
        Self::NotBrought(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_own_streamer_never_goes_back() {
        assert!(is_update(Kind::Usbridge, "v1.2.10", "v1.2.9") && is_update(Kind::Usbridge, "v1.0.0", ""));
        assert!(!is_update(Kind::Usbridge, "v1.2.8", "v1.2.9") && !is_update(Kind::Usbridge, "v1.2.9", "v1.2.9"));
        assert!(is_update(Kind::Usbridge, "nightly", "v1.2.9"), "nobody knows which is older");
        assert!(is_update(Kind::Sunshine, "2026.1", "2026.2") && !is_update(Kind::Sunshine, "", "2026.2"));
        assert_eq!(version("test-v2.0.1\n"), Some([2, 0, 1]));
    }
}
