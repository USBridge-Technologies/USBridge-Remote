//! What the engine does with the streamer: the rules between it, the
//! settings and the guests.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use chrono::Utc;
use usbridge_agent_admin::types::{Capture, Caps, Entitlement, Policy};

use crate::{Engine, account::end_of, config::Config, engine::EngineError, supply::can_download, streamer::{StreamerError, Switched, kind::Kind, outputs::VIRTUAL, rights}};

type Result<T, E = EngineError> = std::result::Result<T, E>;

/// Rights in the streamer's own numbers.
fn limits(policy: &Policy) -> u32 {
    let of = [
        (Caps::VIEW, rights::LIST | rights::VIEW | rights::LAUNCH),
        (Caps::INPUT, rights::MOUSE | rights::KEYBOARD | rights::TOUCH),
        (Caps::PEN, rights::PEN),
        (Caps::GAMEPAD, rights::GAMEPAD),
        (Caps::CLIPBOARD_IN, rights::CLIPBOARD_IN),
        (Caps::CLIPBOARD_OUT, rights::CLIPBOARD_OUT),
        (Caps::FILES, rights::FILES),
    ];
    of.into_iter().filter(|(cap, _)| policy.caps.contains(*cap)).fold(0, |all, (_, right)| all | right)
}

pub(crate) fn known(kind: &str) -> Result<Kind> {
    Kind::parse(kind).ok_or(EngineError::Invalid("there is no such streamer"))
}

fn capture_modes(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Sunshine if cfg!(target_os = "linux") => &["", "kms", "portal", "x11"],
        Kind::Vibepollo if cfg!(target_os = "linux") => &["", "kms", "kwin", "portal", "x11"],
        _ => &[],
    }
}

impl Engine {
    pub async fn restart_streamer(&self) -> Result<()> {
        Ok(self.streamer.restart(&self.config()).await.map(drop)?)
    }

    /// Saves a change a running streamer notices only at its start.
    pub async fn change_streamer(&self, change: impl FnOnce(&mut Config)) -> Result<Config> {
        let old = self.config();
        let new = self.change(change)?;
        if new != old && self.streamer.running() {
            self.streamer.restart(&new).await?;
        }
        Ok(new)
    }

    pub async fn switch_streamer(&self, kind: &str) -> Result<()> {
        let kind = known(kind)?;
        let _work = self.supply.work.lock().await;
        self.bring_if_missing(kind).await?;
        let chosen = self.chosen_monitor().await;
        if let Some(monitor) = &chosen {
            self.choose_monitor(kind, monitor).await?;
        }
        self.keep_virtual(kind)?;
        self.take_streamer(kind).await?;
        // Some tell their names for the monitors only once they run.
        if let Some(monitor) = &chosen && self.choose_monitor(kind, monitor).await? {
            self.restart_streamer().await?;
        }
        Ok(())
    }

    /// The monitor the owner picked, by a name every streamer's list has.
    async fn chosen_monitor(&self) -> Option<String> {
        let pin = self.streamer.pin();
        if pin.is_empty() || pin.starts_with(VIRTUAL) || self.bench.is_aimed() {
            return None;
        }
        let known = self.monitors_for(self.streamer.kind(), Duration::ZERO).await;
        known.into_iter().find(|d| d.pin.as_ref() == Some(&pin)).map(|d| d.key().to_owned())
    }

    /// The virtual monitor is the agent's: another streamer captures the same
    /// one, or none if this one does not.
    fn keep_virtual(&self, kind: Kind) -> Result<()> {
        let now = self.streamer.pin();
        if self.bench.is_aimed() {
            return Ok(());
        }
        if now.starts_with(VIRTUAL) {
            self.streamer.set_pin_of(kind, &now)?;
        } else if self.streamer.pin_of(kind).starts_with(VIRTUAL) {
            self.streamer.set_pin_of(kind, "")?;
        }
        Ok(())
    }

    /// Tells if the streamer has to start anew to notice.
    async fn choose_monitor(&self, kind: Kind, key: &str) -> Result<bool> {
        let known = self.monitors_for(kind, Duration::ZERO).await;
        let pin = known.into_iter().find(|d| d.key() == key).and_then(|d| d.pin);
        Ok(match pin {
            Some(pin) if pin != self.streamer.pin_of(kind) => self.streamer.set_pin_of(kind, &pin)?,
            _ => false,
        })
    }

    /// `supply.work` has to be held.
    pub(crate) async fn take_streamer(&self, kind: Kind) -> Result<Switched> {
        let switched = self.streamer.switch(kind, &self.config()).await?;
        self.change(|c| c.preferred_backend = kind.id().to_owned())?;
        self.unpair_who_cannot_be_limited().await;
        Ok(switched)
    }

    /// Some streamers let everybody they know use the mouse and keyboard.
    pub(crate) async fn unpair_who_cannot_be_limited(&self) {
        if self.streamer.can_limit() {
            return;
        }
        for share in self.access.list().into_iter().filter(|s| !s.rights().caps.contains(Caps::INPUT)) {
            for certificate in &share.fingerprints {
                if let Err(error) = self.streamer.unpair(certificate).await {
                    tracing::warn!(target: "engine", %error, share = share.name(), "a guest who may only watch stays paired");
                }
            }
        }
    }

    pub async fn streamer_port(&self, port: u16) -> Result<Config> {
        // The others are counted from it.
        if !(1030..=65500).contains(&port) {
            return Err(EngineError::Invalid("the port must be from 1030 to 65500"));
        }
        self.change_streamer(|c| c.sunshine_port = port).await
    }

    /// The address the streamer tells its clients, and its port.
    pub async fn streamer_address(&self, host: &str, port: u16) -> Result<Config> {
        let host = if host.trim() == "0.0.0.0" { "" } else { host.trim() };
        if !host.is_empty() && host.parse::<std::net::IpAddr>().is_err() {
            return Err(EngineError::Invalid("this is no IP address"));
        }
        let moved = self.streamer.set(&[("external_ip", host), ("bind_address", host)])?;
        let config = self.config();
        if config.sunshine_port != port.saturating_add(1) {
            return self.streamer_port(port.saturating_add(1)).await;
        }
        if moved && self.streamer.running() {
            self.restart_streamer().await?;
        }
        Ok(config)
    }

    pub fn capture(&self, kind: &str) -> Result<Capture> {
        let kind = known(kind)?;
        let choices = capture_modes(kind).iter().map(|m| (*m).to_owned()).collect();
        Ok(Capture { kind: kind.id().into(), mode: self.config().capture_modes.get(kind.id()).cloned().unwrap_or_default(), choices })
    }

    pub async fn set_capture(&self, kind: &str, mode: &str) -> Result<()> {
        let kind = known(kind)?;
        if !capture_modes(kind).contains(&mode) {
            return Err(EngineError::Invalid("this streamer cannot capture that way"));
        }
        if self.streamer.kind() == kind {
            self.streamer.set(&[("capture", mode)])?;
        }
        self.change_streamer(|c| pick(&mut c.capture_modes, kind, mode)).await.map(drop)
    }

    pub fn channel(&self, kind: &str) -> &'static str {
        if self.config().test_channel(kind) { "test" } else { "release" }
    }

    pub fn set_channel(self: &Arc<Self>, kind: &str, channel: &str) -> Result<()> {
        let kind = known(kind)?;
        if self.channel(kind.id()) == channel {
            return Ok(());
        }
        self.change(|c| pick(&mut c.streamer_channels, kind, if channel == "test" { "test" } else { "" }))?;
        if self.streamer.places.is_downloaded(kind) {
            self.update_streamer(kind);
        }
        Ok(())
    }

    /// Whoever used the old key has to be paired again.
    pub async fn regenerate_key(&self) -> Result<Config> {
        let config = self.change(|c| c.master_key = crate::engine::new_key())?;
        self.usb.look_again();
        for client in self.streamer.clients().await {
            if let Err(error) = self.streamer.unpair(&client.uuid).await {
                tracing::warn!(target: "engine", %error, "a client stays paired");
            }
        }
        if self.streamer.running() {
            self.restart_streamer().await?;
        }
        Ok(config)
    }

    pub fn streamers(&self) -> Entitlement {
        let config = self.config();
        let license = self.account.license();
        let supply = self.supply.state();
        let places = &self.streamer.places;
        let here = |kind| (places.is_downloaded(kind), places.version(kind));
        let (rustshine_staged, rustshine_version) = here(Kind::Usbridge);
        let (vibepollo_staged, vibepollo_version) = here(Kind::Vibepollo);
        let (rubylight_staged, rubylight_version) = here(Kind::Rubylight);
        let (punktfunk_staged, punktfunk_version) = here(Kind::Punktfunk);
        Entitlement {
            linked: license.is_some(),
            expires_at: license.as_ref().and_then(end_of),
            tier: license.map(|l| l.tier).unwrap_or_default(),
            link_in_progress: self.is_paying(),
            download_in_progress: supply.getting.is_some(),
            download_name: supply.getting.map(|k| k.title().to_owned()).unwrap_or_default(),
            progress: supply.progress,
            rustshine_update_in_progress: supply.updating == Some(Kind::Usbridge),
            rustshine_update_offer: !supply.offered.is_empty() && supply.offered != config.streamer_update_snoozed,
            rustshine_available_version: supply.offered,
            vibepollo_update_in_progress: supply.updating == Some(Kind::Vibepollo),
            rubylight_update_in_progress: supply.updating == Some(Kind::Rubylight),
            punktfunk_update_in_progress: supply.updating == Some(Kind::Punktfunk),
            sunshine_update_in_progress: supply.updating == Some(Kind::Sunshine),
            sunshine_updatable: can_download(Kind::Sunshine),
            active_backend: self.streamer.kind().id().into(),
            rustshine_staged,
            rustshine_version,
            vibepollo_available: vibepollo_staged || can_download(Kind::Vibepollo),
            vibepollo_staged,
            vibepollo_version,
            rubylight_available: rubylight_staged || can_download(Kind::Rubylight),
            rubylight_staged,
            rubylight_version,
            punktfunk_available: places.program(Kind::Punktfunk).is_some() || can_download(Kind::Punktfunk),
            punktfunk_staged,
            punktfunk_version,
            sunshine_version: places.version(Kind::Sunshine),
            webrtc_enabled: !config.rustshine_webrtc_disabled,
            webtransport_enabled: !config.rustshine_webtransport_disabled,
            last_error: self.trouble(),
        }
    }

    /// Pairs a guest's Moonlight. The certificate ends with the share.
    pub async fn pair_guest(self: &Arc<Self>, share: &str, certificate: &str, pin: &str) -> Result<()> {
        let rights = self.access.get(share).ok_or(EngineError::Invalid("there is no such access"))?.rights();
        let limited = self.streamer.can_limit();
        if !limited && !rights.caps.contains(Caps::INPUT) {
            return Err(EngineError::Invalid("this streamer cannot keep a guest from the mouse and keyboard; use the browser"));
        }
        // First, so that ending the share meanwhile ends the certificate too.
        self.access.bind_certificate(share, certificate)?;
        if let Err(error) = self.streamer.submit_pin(pin).await {
            self.access.forget_certificate(share, certificate)?;
            return Err(error.into());
        }
        let (engine, share, certificate) = (self.clone(), share.to_owned(), certificate.to_owned());
        tokio::spawn(async move { engine.watch_pairing(&share, &certificate, limited).await });
        Ok(())
    }

    async fn watch_pairing(&self, share: &str, certificate: &str, limited: bool) {
        for _ in 0..240 {
            if !self.streamer.is_paired(certificate) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
            let now = self.access.get(share).filter(|s| s.live(Utc::now().timestamp()));
            let done = match now {
                Some(share) if limited => self.streamer.limit(certificate, limits(&share.rights())).await,
                Some(_) => Ok(()),
                None => Err(StreamerError::NoSuchClient),
            };
            if let Err(error) = done {
                tracing::warn!(target: "engine", %error, share, "the guest is not let in");
                if let Err(error) = self.streamer.unpair(certificate).await {
                    tracing::error!(target: "engine", %error, share, "a guest stays paired");
                }
            }
            return;
        }
        let _ = self.access.forget_certificate(share, certificate);
    }
}

/// An empty value is what a kind has by itself.
fn pick(map: &mut BTreeMap<String, String>, kind: Kind, value: &str) {
    if value.is_empty() {
        map.remove(kind.id());
    } else {
        map.insert(kind.id().into(), value.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guest_gets_only_what_was_given() {
        assert_eq!(limits(&Policy::viewer()), 0x0700_0000);
        assert_eq!(limits(&Policy::operator()), 0x0700_0000 | 0x1a00 | 0x3_0000);
        assert_eq!(limits(&Policy::default()), 0);
    }

    #[tokio::test]
    async fn another_streamer_captures_the_same_virtual_monitor() {
        let folder = tempfile::tempdir().unwrap();
        let engine = crate::engine::tests::engine(folder.path());
        *crate::engine::lock(&engine.streamer.kind) = Kind::Rubylight;
        engine.streamer.set_pin("virtual:2560x1440@120").unwrap();
        for kind in Kind::ALL {
            engine.keep_virtual(kind).unwrap();
            assert_eq!(engine.streamer.pin_of(kind), "virtual:2560x1440@120");
        }
        engine.streamer.set_pin("").unwrap();
        for kind in Kind::ALL {
            engine.keep_virtual(kind).unwrap();
            assert_eq!(engine.streamer.pin_of(kind), "");
        }
    }

    /// Elsewhere only the streamers themselves can tell their names.
    #[cfg(windows)]
    #[tokio::test]
    async fn another_streamer_captures_the_same_monitor() {
        use usbridge_agent_host::screens::Stage;

        use crate::engine::{Desk, tests::engine_with};

        let folder = tempfile::tempdir().unwrap();
        let engine = engine_with(folder.path(), Desk { screens: Box::new(Stage::with(&["DELL", "LG"])), ..Desk::none() });
        *crate::engine::lock(&engine.streamer.kind) = Kind::Rubylight;
        assert_eq!(engine.chosen_monitor().await, None, "nobody picked one");
        let second = engine.monitors_for(Kind::Rubylight, Duration::ZERO).await.into_iter().find(|d| d.monitor_id == "id-LG").unwrap();
        engine.streamer.set_pin(second.pin.as_deref().unwrap()).unwrap();
        let chosen = engine.chosen_monitor().await.unwrap();
        assert_eq!(chosen, "id-LG");
        assert!(engine.choose_monitor(Kind::Punktfunk, &chosen).await.unwrap());
        assert_eq!(engine.streamer.pin_of(Kind::Punktfunk), second.pin.unwrap());
        assert!(!engine.choose_monitor(Kind::Punktfunk, &chosen).await.unwrap(), "it has it already");
    }
}
