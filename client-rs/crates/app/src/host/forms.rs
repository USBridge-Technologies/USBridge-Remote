//! What a dialog about the machine asks, and what happens when it is
//! confirmed. One dialog draws them all.

use std::{net::Ipv4Addr, time::Duration};

use usbridge_core::api::{AgentClient, types::*};

use super::{Facts, devices::{self, Kind, Profile}, view};

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    AddDisplay,
    RemoveDisplay(String),
    DeleteImage(String),
    Profile(Profile),
    Edid(String),
    Address(Interface),
    Join(String),
    TailscaleIn,
    TailscaleOut,
    Timing,
    Format,
    Reboot,
    Press(PanelButton, Duration),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Text,
    Password,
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

const SIZES: [(u32, u32); 3] = [(1920, 1080), (2560, 1440), (3840, 2160)];
const OWN_SIZE: &str = "3";
const FIXED: &str = "1";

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
                let sizes = SIZES.iter().map(|(w, h)| format!("{w}×{h}")).chain(["Other…".into()]).collect();
                let mut fields = vec![field("Resolution", "", Input::Choice(sizes), "0"), own("Width", "1920"), own("Height", "1080"), field("Frame rate", "", Input::Text, "60")];
                if can_be_main {
                    fields.push(field("Make it the main display", "The taskbar and new windows open on it.", Input::Switch, "1"));
                }
                Self::new(act, "Add virtual display", "", "Add").fields(fields)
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
                    _ => "The machine sees the new monitor after the KVM is unplugged from power and plugged in again.",
                };
                let faster = match chip {
                    "ms2130" => Some("120 and 240 Hz modes"),
                    "ms2109" if !own => Some("120 and 240 Hz modes"),
                    "lt6911" if !own => Some("120 Hz mode at 720p"),
                    _ => None,
                };
                let title = facts.edid.presets.iter().find(|p| p.id == *id).map_or_else(|| "Change the monitor?".into(), |p| format!("Appear as {}?", view::preset_name(p)));
                Self::new(act, title, note, "Write").fields(faster.map(|name| field(name, "", Input::Switch, "1")).into_iter().collect())
            }
            Act::Address(interface) => {
                let (title, config) = match interface {
                    Interface::Ethernet => ("Ethernet address", &facts.network.ethernet.config),
                    Interface::Wifi => ("Wi-Fi address", &facts.network.wifi.config),
                };
                let fixed = |name, hint, value: &str| Field { when: Some((0, FIXED)), ..field(name, hint, Input::Text, value) };
                let fields = vec![
                    field("Address", "", Input::Choice(vec!["Automatic (DHCP)".into(), "Fixed".into()]), if config.mode == "static" { FIXED } else { "0" }),
                    fixed("IP address", "192.168.1.20", &config.ip),
                    fixed("Network mask", "255.255.255.0", &config.netmask),
                    fixed("Gateway", "192.168.1.1", &config.gateway),
                    fixed("DNS server", "192.168.1.1", &config.dns),
                ];
                Self::new(act, title, "A wrong address can cut this connection off. The KVM's own screen, or its USB cable, can set it right.", "Apply").fields(fields)
            }
            Act::Join(ssid) => {
                let title = format!("Connect to {ssid}");
                Self::new(act, title, "If the KVM is reached over Wi-Fi now, this session ends.", "Connect").fields(vec![field("Password", "", Input::Password, "")])
            }
            Act::TailscaleIn => Self::new(act, "Sign the KVM in to Tailscale", "Without a key, a page opens where you sign in.", "Sign in").fields(vec![field("Auth key (optional)", "tskey-auth-…", Input::Password, "")]),
            Act::TailscaleOut => Self::new(act, "Log the KVM out of Tailscale?", "It can then only be reached on its own network. If this session runs over Tailscale, it ends.", "Log out").dangerous(),
            Act::Timing => {
                let timing = &facts.card.snapshots;
                Self::new(act, "When snapshots are taken", "", "Save").fields(vec![
                    field("Seconds without changes", "", Input::Text, timing.quiet_period_sec.to_string()),
                    field("Minutes between snapshots while files keep changing", "", Input::Text, (timing.max_snapshot_interval_sec / 60).to_string()),
                ])
            }
            Act::Format => Self::new(act, "Format the SD card?", "Everything on it is lost.", "Format").dangerous(),
            Act::Reboot => Self::new(act, "Restart the KVM?", "The session ends. The KVM is back in about a minute.", "Restart").dangerous(),
            Act::Press(PanelButton::Reset, _) => Self::new(act, "Reset the machine?", "It restarts at once, and unsaved work is lost.", "Reset").dangerous(),
            Act::Press(PanelButton::Power, hold) if hold.is_zero() => Self::new(act, "Press the power button?", "", "Press").dangerous(),
            Act::Press(PanelButton::Power, _) => Self::new(act, "Cut the power?", "The machine turns off at once, and unsaved work is lost.", "Turn off").dangerous(),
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
        let (width, height) = match self.value(0).parse().ok().and_then(|i: usize| SIZES.get(i)) {
            Some(size) => *size,
            None => (self.number(1)?, self.number(2)?),
        };
        Ok(VirtualDisplay { width, height, fps: self.number(3)?, primary: self.value(4) == "1", exclusive: false })
    }

    fn address(&self) -> Result<IpConfig, String> {
        if self.value(0) != FIXED {
            return Ok(IpConfig { mode: "dhcp".into(), ..Default::default() });
        }
        for (index, required) in [(1, true), (2, true), (3, false), (4, false)] {
            let value = self.value(index);
            if (required || !value.is_empty()) && value.parse::<Ipv4Addr>().is_err() {
                return Err(format!("{}: enter an address like {}.", self.fields[index].name, self.fields[index].hint));
            }
        }
        let text = |index| self.value(index).to_owned();
        Ok(IpConfig { mode: "static".into(), ip: text(1), netmask: text(2), gateway: text(3), dns: text(4) })
    }

    /// Does it. May answer with a page for the user to open.
    pub async fn submit(self, agent: &AgentClient, facts: &Facts) -> Result<Option<String>, String> {
        let done = match &self.act {
            Act::AddDisplay => agent.add_virtual_display(&self.display()?).await,
            Act::RemoveDisplay(id) => agent.remove_virtual_display(id).await,
            Act::DeleteImage(name) => agent.delete_image(name).await,
            Act::Profile(profile) => return change_profile(agent, facts, *profile).await.map(|()| None),
            Act::Edid(id) => agent.set_edid(id, self.value(0) == "1").await,
            Act::Address(interface) => agent.set_ip(*interface, &self.address()?).await,
            Act::Join(ssid) => agent.join_wifi(ssid, &self.fields[0].value).await,
            Act::TailscaleIn => {
                let status = agent.tailscale_sign_in(self.value(0)).await.map_err(|e| e.to_string())?;
                return Ok(Some(status.auth_url).filter(|url| !status.logged_in && !url.is_empty()));
            }
            Act::TailscaleOut => agent.tailscale_sign_out().await,
            Act::Timing => {
                let timing = SnapshotTiming { quiet_period_sec: self.number(0)?, max_snapshot_interval_sec: self.number(1)?.saturating_mul(60), ..facts.card.snapshots.clone() };
                agent.set_snapshot_timing(&timing).await
            }
            Act::Format => agent.format_sd_card().await,
            Act::Reboot => agent.reboot().await,
            Act::Press(button, hold) => agent.press(*button, *hold).await,
        };
        done.map(|()| None).map_err(|e| e.to_string())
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
    devices::apply(agent, devices::Change::Replace(wanted)).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(form: &mut Form, values: &[(usize, &str)]) {
        values.iter().for_each(|(i, v)| form.fields[*i].value = (*v).into());
    }

    #[test]
    fn a_fixed_address_is_checked_and_asked_for_only_when_wanted() {
        let mut facts = Facts::default();
        facts.network.ethernet.config = IpConfig { mode: "dhcp".into(), ..Default::default() };
        let mut form = Form::of(Act::Address(Interface::Ethernet), &facts, false);
        assert_eq!(form.asked().count(), 1);
        assert_eq!(form.address().unwrap().mode, "dhcp");
        set(&mut form, &[(0, "1"), (1, "10.0.0.300"), (2, "255.255.255.0")]);
        assert_eq!(form.asked().count(), 5);
        assert!(form.address().unwrap_err().starts_with("IP address"));
        set(&mut form, &[(1, " 10.0.0.30 ")]);
        assert_eq!(form.address().unwrap(), IpConfig { mode: "static".into(), ip: "10.0.0.30".into(), netmask: "255.255.255.0".into(), ..Default::default() });
    }

    #[test]
    fn a_display_of_any_size() {
        let mut form = Form::of(Act::AddDisplay, &Facts::default(), true);
        assert_eq!(form.asked().count(), 3);
        set(&mut form, &[(0, "2"), (3, "120")]);
        let made = form.display().unwrap();
        assert_eq!((made.width, made.height, made.fps, made.primary), (3840, 2160, 120, true));
        set(&mut form, &[(0, OWN_SIZE), (1, "1000"), (2, "0")]);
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
