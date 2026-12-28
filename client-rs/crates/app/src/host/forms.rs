//! What a dialog about the machine asks, and what happens when it is
//! confirmed. One dialog draws them all.

use std::net::Ipv4Addr;

use usbridge_core::api::{AgentClient, types::*};

use super::{Facts, devices::{self, Kind, Profile}, view};

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    AddDisplay,
    RemoveDisplay(String),
    DeleteImage(String),
    Profile(Profile),
    Edid(String),
    Address(Interface, IpConfig),
    TailscaleOut,
    Format,
    Reboot,
    /// In place of what has no room beside it.
    Instead(DeviceStart),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Text,
    /// The value is the index.
    Choice(Vec<String>),
    /// The value is "1" when on.
    Switch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub hint: String,
    pub input: Input,
    pub value: String,
    /// Asked only while another field has this value.
    pub when: Option<(usize, &'static str)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub act: Act,
    pub title: String,
    pub note: String,
    pub confirm: &'static str,
    pub dangerous: bool,
    pub fields: Vec<Field>,
}

fn field(name: &str, hint: &str, input: Input, value: impl Into<String>) -> Field {
    Field { name: name.into(), hint: hint.into(), input, value: value.into(), when: None }
}

const SIZES: [(&str, u32, u32); 3] = [("1080p", 1920, 1080), ("1440p", 2560, 1440), ("4K", 3840, 2160)];
/// Of these sizes. Another is typed with a size of one's own.
const RATE: u32 = 60;
const OWN_SIZE: &str = "3";

impl Form {
    fn new(act: Act, title: impl Into<String>, note: impl Into<String>, confirm: &'static str) -> Self {
        Self { act, title: title.into(), note: note.into(), confirm, dangerous: false, fields: Vec::new() }
    }
    fn dangerous(self) -> Self {
        Self { dangerous: true, ..self }
    }
    fn fields(self, fields: Vec<Field>) -> Self {
        Self { fields, ..self }
    }

    /// The question before `act`, filled with what is set now.
    pub fn of(act: Act, facts: &Facts, can_be_main: bool) -> Self {
        match &act {
            Act::AddDisplay => {
                let own = |name, value: &str| Field { when: Some((0, OWN_SIZE)), ..field(name, "", Input::Text, value) };
                let sizes = SIZES.iter().map(|(name, w, h)| format!("{name} ({w}x{h}) @ {RATE}Hz")).chain(["Custom...".into()]).collect();
                let mut fields = vec![field("Preset", "", Input::Choice(sizes), "0"), own("Width", "1920"), own("Height", "1080"), own("FPS", "60")];
                if can_be_main {
                    fields.push(field("Make it the main display", "The taskbar and new windows open on it. Turn it off any time with the display's Main switch.", Input::Switch, "1"));
                }
                Self::new(act, "Add virtual display", "Pick a preset or enter a custom resolution for the video pipe.", "Add").fields(fields)
            }
            Act::RemoveDisplay(_) => Self::new(act, "Remove the virtual display?", "Its windows move to the other screens. You can add it again at any time.", "Remove").dangerous(),
            Act::DeleteImage(name) => {
                let title = format!("Delete {name}?");
                Self::new(act, title, "The file is deleted from the KVM's storage.", "Delete").dangerous()
            }
            Act::Profile(_) => Self::new(act, "Change the device profile?", "Drives, the network card and backups are disconnected from the machine, and keyboard and mouse connect anew.", "Change"),
            Act::Edid(id) => {
                let chip = facts.edid.chip.as_str();
                let own = facts.edid.presets.first().is_some_and(|p| p.id == *id);
                let note = match chip {
                    "ms2130" => "Takes about four minutes. Leave the capture card connected. The machine sees the new monitor after the card is unplugged and plugged in again.",
                    "ms2109" => "Takes a few seconds. The machine sees the new monitor after the capture card is unplugged and plugged in again.",
                    "rk628" => "The machine sees the new monitor at once: its screen goes dark for a moment, and a stream starts anew.",
                    _ => "The machine sees the new monitor after the KVM is unplugged from power and plugged in again.",
                };
                let faster = match chip {
                    "ms2130" => Some("120 and 240 Hz modes"),
                    "ms2109" | "rk628" if !own => Some("120 and 240 Hz modes"),
                    "lt6911" if !own => Some("120 Hz mode at 720p"),
                    _ => None,
                };
                let title = facts.edid.presets.iter().find(|p| p.id == *id).map_or_else(|| "Change the monitor?".into(), |p| format!("Appear as {}?", view::preset_name(p)));
                Self::new(act, title, note, "Write").fields(faster.map(|name| field(name, "", Input::Switch, "1")).into_iter().collect())
            }
            Act::Address(interface, config) => {
                let name = if *interface == Interface::Wifi { "Wi-Fi" } else { "Ethernet" };
                let title = if config.mode == "static" { format!("Give {name} the address {}?", config.ip) } else { format!("Give {name} an automatic address?") };
                Self::new(act, title, "A wrong address can cut this connection off. The KVM's own screen, or its USB cable, can set it right.", "Apply")
            }
            Act::TailscaleOut => Self::new(act, "Log the KVM out of Tailscale?", "It can then only be reached on its own network. If this session runs over Tailscale, it ends.", "Log out").dangerous(),
            Act::Format => Self::new(act, "Format the SD card?", "Everything on it is lost.", "Format").dangerous(),
            Act::Instead(device) if device.device == "gamepad" => {
                Self::new(act, "Disconnect the keyboard and mouse?", "An XInput gamepad has to be alone on the KVM's USB port. In DirectInput they work side by side.", "Continue")
            }
            Act::Instead(_) => Self::new(act, "Disconnect the gamepad?", "An XInput gamepad has to be alone on the KVM's USB port.", "Continue"),
            Act::Reboot => Self::new(act, "Restart the KVM?", "The session ends. The KVM is back in about a minute.", "Restart").dangerous(),
        }
    }

    /// The fields that apply now, with their places in `fields`.
    pub fn asked(&self) -> impl Iterator<Item = (usize, &Field)> {
        self.fields.iter().enumerate().filter(|(_, f)| f.when.is_none_or(|(other, value)| self.value(other) == value))
    }

    fn value(&self, index: usize) -> &str {
        self.fields.get(index).map_or("", |f| f.value.trim())
    }

    fn number(&self, index: usize) -> Result<u32, String> {
        let name = self.fields.get(index).map_or("", |f| &f.name);
        self.value(index).parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("{name}: enter a number above zero."))
    }

    fn display(&self) -> Result<VirtualDisplay, String> {
        let (width, height, fps) = match self.value(0).parse().ok().and_then(|i: usize| SIZES.get(i)) {
            Some((_, width, height)) => (*width, *height, RATE),
            None => (self.number(1)?, self.number(2)?, self.number(3)?),
        };
        Ok(VirtualDisplay { width, height, fps, primary: self.value(4) == "1", exclusive: false })
    }

    pub async fn submit(self, agent: &AgentClient, facts: &Facts) -> Result<(), String> {
        let done = match &self.act {
            Act::AddDisplay => agent.add_virtual_display(&self.display()?).await,
            Act::RemoveDisplay(id) => agent.remove_virtual_display(id).await,
            Act::DeleteImage(name) => agent.delete_image(name).await,
            Act::Instead(device) => {
                let info = agent.device_info().await.map_err(|e| e.to_string())?;
                let change = devices::change(&info, |d| in_the_way(device, d), Some(device.clone()))?;
                return devices::apply(agent, change).await.map(drop).map_err(|e| e.to_string());
            }
            Act::Profile(profile) => return change_profile(agent, facts, *profile).await,
            Act::Edid(id) => agent.set_edid(id, self.value(0) == "1").await,
            Act::Address(interface, config) => agent.set_ip(*interface, config).await,
            Act::TailscaleOut => agent.tailscale_sign_out().await,
            Act::Format => agent.format_sd_card().await,
            Act::Reboot => agent.reboot().await,
        };
        done.map_err(|e| e.to_string())
    }
}

/// Whether `old` has no room beside an XInput gamepad, or is one beside `new`.
fn in_the_way(new: &DeviceStart, old: &Device) -> bool {
    match devices::kind(old) {
        Kind::Gamepad => true,
        Kind::Keyboard | Kind::Mouse => new.device == "gamepad",
        _ => false,
    }
}

/// Whether the KVM would understand it.
pub fn check_address(config: &IpConfig) -> Result<(), String> {
    if config.mode != "static" {
        return Ok(());
    }
    let parts = [("IP address", &config.ip, true), ("Network mask", &config.netmask, true), ("Gateway", &config.gateway, false), ("DNS server", &config.dns, false)];
    match parts.into_iter().find(|(_, value, required)| (*required || !value.is_empty()) && value.parse::<Ipv4Addr>().is_err()) {
        Some((name, ..)) => Err(format!("{name}: enter an address like 192.168.1.20.")),
        None => Ok(()),
    }
}

async fn change_profile(agent: &AgentClient, facts: &Facts, profile: Profile) -> Result<(), String> {
    let (keyboard, sound) = devices::identity_for(profile, &facts.identity);
    agent.set_usb_identity(&keyboard, &sound, profile.id()).await.map_err(|e| e.to_string())?;
    if profile == Profile::Full {
        return Ok(());
    }
    let mouse = devices::find(&facts.devices, Kind::Mouse);
    let relative = profile.relative_mouse().unwrap_or_else(|| mouse.is_some_and(devices::is_relative));
    let mut wanted = vec![devices::keyboard(), devices::mouse(relative)];
    if profile == Profile::KeyboardMouseSound {
        wanted.push(devices::sound("uac1"));
    }
    devices::apply(agent, devices::Change::Replace(wanted)).await.map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(form: &mut Form, values: &[(usize, &str)]) {
        values.iter().for_each(|(i, v)| form.fields[*i].value = (*v).into());
    }

    #[test]
    fn a_fixed_address_is_checked() {
        let automatic = IpConfig { mode: "dhcp".into(), ..Default::default() };
        assert!(check_address(&automatic).is_ok());
        let mut fixed = IpConfig { mode: "static".into(), ip: "10.0.0.300".into(), netmask: "255.255.255.0".into(), ..Default::default() };
        assert!(check_address(&fixed).unwrap_err().starts_with("IP address"));
        fixed.ip = "10.0.0.30".into();
        assert!(check_address(&fixed).is_ok());
        fixed.dns = "router".into();
        assert!(check_address(&fixed).unwrap_err().starts_with("DNS server"));
    }

    #[test]
    fn a_display_of_any_size() {
        let mut form = Form::of(Act::AddDisplay, &Facts::default(), true);
        assert_eq!(form.asked().map(|(_, f)| f.name.as_str()).collect::<Vec<_>>(), ["Preset", "Make it the main display"]);
        set(&mut form, &[(0, "2")]);
        let made = form.display().unwrap();
        assert_eq!((made.width, made.height, made.fps, made.primary), (3840, 2160, 60, true));
        set(&mut form, &[(0, OWN_SIZE), (3, "120")]);
        assert_eq!((form.asked().count(), form.display().unwrap().fps), (5, 120));
        set(&mut form, &[(1, "1000"), (2, "0")]);
        assert!(form.display().unwrap_err().starts_with("Height"));
    }

    #[test]
    fn a_monitor_is_written_with_what_the_chip_can() {
        let edid = EdidStatus { chip: "ms2109".into(), presets: ["own", "fast"].map(|id| EdidPreset { id: id.into(), ..Default::default() }).into(), ..Default::default() };
        let facts = Facts { edid, ..Default::default() };
        assert_eq!(Form::of(Act::Edid("own".into()), &facts, false).fields.len(), 0);
        assert_eq!(Form::of(Act::Edid("fast".into()), &facts, false).fields.len(), 1);
    }
}
