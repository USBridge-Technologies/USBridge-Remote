//! Gets the machine ready: the right screen, a keyboard and a mouse.

use std::time::Duration;

use usbridge_core::{api::{AgentClient, ApiError, types::{DeviceInfo, DeviceStart, VideoInfo, VirtualDisplay}}, settings::VideoPreferences};
use usbridge_rt::timeout;

use super::{ConnectError, choices, pads};
use crate::host::devices::{self, Kind};

/// A host brings its virtual monitor up within this.
pub(super) const PREPARE: Duration = Duration::from_secs(20);

/// A virtual screen to make for the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualScreen {
    pub refresh: u32,
    pub primary: bool,
    pub exclusive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Whatever the machine streams now.
    Current,
    Physical,
    Virtual(VirtualScreen),
}

/// Gets the machine ready: the right screen, and a keyboard and a mouse.
pub(super) async fn prepare(agent: &AgentClient, info: Option<&VideoInfo>, screen: Screen, video: &VideoPreferences) -> Result<(), ConnectError> {
    match screen {
        Screen::Virtual(display) => {
            agent.add_virtual_display(&VirtualDisplay { width: video.width, height: video.height, fps: video.fps, primary: display.primary, exclusive: display.exclusive }).await?;
            agent.select_monitor(&format!("virtual:{}x{}@{}", video.width, video.height, display.refresh.max(video.fps))).await?;
        }
        Screen::Physical if info.is_some_and(|i| choices::is_virtual(&i.device)) => {
            let monitors = agent.monitors().await?;
            agent.select_monitor(&choices::physical(&monitors).ok_or(ConnectError::NoScreen)?.path).await?;
        }
        Screen::Physical | Screen::Current => {}
    }
    // An agent without these still streams.
    // Starting the stream over leaves devices as the user has set them since.
    let input = async { if screen == Screen::Current { Ok(()) } else { connect_input(agent).await } };
    let (session, input) = tokio::join!(timeout(PREPARE, agent.begin_video_session()), timeout(PREPARE, input));
    if let Ok(Err(error)) = session {
        tracing::info!(target: "video", %error, "the agent was not told of the session");
    }
    if let Ok(Err(error)) = input {
        tracing::warn!(target: "input", %error, "keyboard and mouse were not connected");
    }
    Ok(())
}

/// The keyboard and mouse still missing. Adding any restarts all USB devices
/// of a KVM, so it is left alone while a drive is connected. Its network, which
/// may always be there, and its sound come back by themselves.
fn missing_input(info: &DeviceInfo) -> Vec<DeviceStart> {
    let has = |wanted: Kind| devices::find(info, wanted).is_some();
    let keyboard = has(Kind::Keyboard);
    // The pointer over the picture is put in places. One that is only moved
    // would not follow it.
    let mouse = devices::connected(info).any(|d| devices::kind(d) == Kind::Mouse && !devices::is_relative(d));
    let busy = info.mount_in_progress || devices::is_kvm(info) && ([Kind::Drive, Kind::Mtp, Kind::Other].into_iter().any(has) || pads::has_lone_pad(info));
    if keyboard && mouse || busy {
        return Vec::new();
    }
    vec![
        DeviceStart { device: "keyboard".into(), keyboard_mode: Some(true), ..Default::default() },
        DeviceStart { device: "mouse".into(), kind: "absolute".into(), display_count: Some(1), ..Default::default() },
    ]
}

async fn connect_input(agent: &AgentClient) -> Result<(), ApiError> {
    let missing = missing_input(&agent.device_info().await?);
    if missing.is_empty() { Ok(()) } else { agent.add_devices(&missing).await }
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::Device;

    use super::*;

    fn info(os: &str, kinds: &[&str]) -> DeviceInfo {
        let device = |kind: &&str| Device { kind: (*kind).into(), status: "connected".into(), ..Default::default() };
        DeviceInfo { agent_os: os.into(), devices: kinds.iter().map(device).collect(), ..Default::default() }
    }

    #[test]
    fn missing_input_is_connected_together() {
        let names = |i: &DeviceInfo| missing_input(i).into_iter().map(|d| d.device).collect::<Vec<_>>();
        assert_eq!(names(&info("windows", &[])), ["keyboard", "mouse"]);
        assert_eq!(names(&info("windows", &["keyboard:0", "mouse"])), ["keyboard", "mouse"], "a touchpad cannot be placed");
        assert!(names(&info("windows", &["keyboard", "absolute:1"])).is_empty());
    }

    #[test]
    fn a_kvm_gets_a_mouse_that_can_be_placed() {
        let kvm = |kinds: &[&str]| missing_input(&info("usbridge", kinds)).len();
        assert_eq!(kvm(&["keyboard", "mouse", "rndis:usbsetup"]), 2, "its own network is no reason to leave a mouse that does nothing");
        assert_eq!(kvm(&["keyboard", "mouse", "usbaudio:uac2"]), 2);
        assert_eq!(kvm(&["keyboard", "absolute", "rndis:usbsetup"]), 0);
    }

    #[test]
    fn a_kvm_with_a_drive_is_not_restarted() {
        for kind in ["local", "nbd", "mtp", "iso"] {
            assert!(missing_input(&info("USBridge OS", &["mouse", kind])).is_empty(), "{kind}");
        }
        assert_eq!(missing_input(&info("linux", &["iso"])).len(), 2, "a software agent has no USB to restart");
        assert!(missing_input(&DeviceInfo { mount_in_progress: true, ..info("linux", &[]) }).is_empty());
    }
}
