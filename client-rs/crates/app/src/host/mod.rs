//! The machine a session is with, as equipment: what is connected to it, how
//! a KVM is set up. What the user sees of it is in `pages::host`.

pub mod devices;
pub mod forms;
pub mod view;

use std::{collections::HashMap, time::Duration};

use usbridge_core::api::{AgentClient, ApiError, types::*};
use usbridge_stream::pads::Pad;

use usbridge_usb::Found;

pub use crate::session::{images::Shown, uplink::Here, usb::Stage};
use crate::ui::HostPage;

const EVENTS: u32 = 100;
const POLL: Duration = Duration::from_secs(5);
/// While something is under way.
const FAST_POLL: Duration = Duration::from_millis(1500);

/// What the machine last said, as far as the open page needs it.
#[derive(Debug, Default, Clone)]
pub struct Facts {
    pub devices: DeviceInfo,
    pub video: VideoInfo,
    pub monitors: Vec<SystemDevice>,
    pub outputs: Vec<SystemDevice>,
    pub output: AudioInfo,
    pub drives: Vec<Drive>,
    pub snapshots: Vec<Snapshot>,
    pub identity: UsbIdentityStatus,
    pub edid: EdidStatus,
    pub network: NetworkStatus,
    pub tailscale: Option<TailscaleStatus>,
    pub power: PowerSettings,
    pub update: Option<UpdateStatus>,
    pub about: Vec<(String, Vec<InfoRow>)>,
    pub card: SdCard,
    pub events: Vec<KvmEvent>,
    pub passthrough: Option<PassthroughStatus>,
}

/// An older agent has less to say, which is no failure.
fn known<T: Default>(answer: Result<T, ApiError>) -> Result<T, ApiError> {
    match answer {
        Err(ApiError::Unsupported) => Ok(T::default()),
        answer => answer,
    }
}

fn maybe<T>(answer: Result<T, ApiError>) -> Result<Option<T>, ApiError> {
    known(answer.map(Some))
}

impl Facts {
    pub async fn load(agent: &AgentClient, page: HostPage) -> Result<Self, ApiError> {
        let mut facts = Self::default();
        match page {
            HostPage::Control | HostPage::Benchmark => {}
            HostPage::Overview => {
                let (devices, video, monitors, outputs, output, identity, edid) = tokio::join!(
                    agent.device_info(), agent.video_info(), agent.monitors(), agent.audio_devices(), agent.audio_info(), agent.usb_identity(), agent.edid(),
                );
                facts.devices = devices?;
                facts.video = known(video)?;
                facts.monitors = known(monitors)?;
                facts.outputs = known(outputs)?;
                facts.output = known(output)?;
                // Only a KVM has one, and a guest may not see it.
                facts.identity = identity.unwrap_or_default();
                facts.edid = edid.unwrap_or_default();
            }
            HostPage::Usb => {
                let (devices, passthrough) = tokio::join!(agent.device_info(), agent.passthrough_status());
                facts.devices = devices?;
                facts.passthrough = maybe(passthrough)?;
            }
            HostPage::Storage => {
                let (devices, drives, snapshots, identity, card) = tokio::join!(agent.device_info(), agent.drives(), agent.snapshots(), agent.usb_identity(), agent.sd_card());
                facts.devices = devices?;
                if !facts.is_kvm() {
                    return Ok(facts);
                }
                facts.drives = known(drives)?.drives;
                facts.snapshots = known(snapshots)?;
                facts.identity = identity.unwrap_or_default();
                facts.card = card.unwrap_or_default();
            }
            HostPage::Profile => {
                let (devices, identity, edid) = tokio::join!(agent.device_info(), agent.usb_identity(), agent.edid());
                facts.devices = devices?;
                if !facts.is_kvm() {
                    return Ok(facts);
                }
                facts.identity = known(identity)?;
                facts.edid = known(edid)?;
            }
            HostPage::Network => {
                let (network, tailscale) = tokio::join!(agent.network(), agent.tailscale());
                facts.network = known(network)?;
                facts.tailscale = maybe(tailscale)?;
            }
            HostPage::System => {
                let (power, update, menu) = tokio::join!(agent.power_settings(), agent.update_status(), agent.settings_menu());
                facts.power = known(power)?;
                facts.update = maybe(update)?;
                for section in known(menu)?.into_iter().filter(|s| s.kind == "rows") {
                    facts.about.push((section.title, known(agent.settings_rows(&section.id).await)?));
                }
            }
            HostPage::SdCard => facts.card = known(agent.sd_card().await)?,
            HostPage::Events => facts.events = known(agent.events(EVENTS).await)?,
        }
        Ok(facts)
    }

    pub fn is_kvm(&self) -> bool {
        devices::is_kvm(&self.devices)
    }

    pub fn profile(&self) -> devices::Profile {
        devices::Profile::of(&self.identity.profile)
    }

    /// When to ask again.
    pub fn poll(&self) -> Duration {
        let busy = self.devices.mount_in_progress || self.edid.writing || self.card.formatting || self.network.wifi.connecting || self.update.as_ref().is_some_and(|u| u.checking || u.updating);
        if busy { FAST_POLL } else { POLL }
    }
}

/// What was chosen in rows but is not in effect: ways to connect devices that
/// are off, a network to join. Lives as long as the session.
pub type Modes = HashMap<String, usize>;

/// The state behind the machine's pages.
#[derive(Default)]
pub struct Host {
    pub facts: Facts,
    pub modes: Modes,
    /// The devices of this computer that the machine may be given.
    pub here: Here,
    /// The gamepads of this computer.
    pub pads: Vec<Pad>,
    /// All its USB devices, and how far each is on its way to the machine.
    pub usb: Vec<(Found, Stage)>,
    /// Its disk images.
    pub images: Vec<Shown>,
    /// The user can choose files here, and the machine takes them.
    pub adds_images: bool,
    /// What was typed into rows and not used yet.
    pub typing: HashMap<String, String>,
    /// What the last scan found.
    pub networks: Vec<WifiNetwork>,
    pub shown: Vec<view::Section>,
    pub form: Option<forms::Form>,
    /// Counts visits to pages, so an answer for an earlier one is dropped.
    pub visit: u64,
}

impl Host {
    pub fn remembered(&self, id: &str) -> usize {
        self.modes.get(id).copied().unwrap_or(0)
    }

    pub fn typed(&self, id: &str) -> Option<&str> {
        self.typing.get(id).map(String::as_str)
    }
}
