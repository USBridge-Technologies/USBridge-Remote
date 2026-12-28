//! What it takes to change the devices a machine is given. An agent on a
//! computer only knows whole sets, and so does a KVM when one goes away:
//! what stays connected has to be asked for again.

use std::{collections::BTreeMap, sync::{LazyLock, Mutex}};

use usbridge_core::api::{AgentClient, ApiError, types::{Device, DeviceInfo, DeviceStart, EndpointCount, UsbIdentity, UsbIdentityStatus}};
use usbridge_stream::uplink::Takes;

use crate::app::lock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
    Network,
    Gamepad,
    Sound,
    /// An image the machine sees as a disk or a disc.
    Drive,
    /// The backup folder or a snapshot, shown as a media device.
    Mtp,
    Other,
}

pub fn is_kvm(info: &DeviceInfo) -> bool {
    info.agent_os.to_lowercase().contains("usbridge")
}

/// `type` is the kind on a KVM, and only the variant on a computer.
pub fn kind(device: &Device) -> Kind {
    let word = |text: &str| match text.split(':').next().unwrap_or_default() {
        "keyboard" => Kind::Keyboard,
        "mouse" | "absolute" | "double" | "touchscreen" => Kind::Mouse,
        "rndis" => Kind::Network,
        "gamepad" => Kind::Gamepad,
        "usbaudio" => Kind::Sound,
        "mtp" => Kind::Mtp,
        "local" | "nbd" | "disk" | "drive" => Kind::Drive,
        _ => Kind::Other,
    };
    match word(&device.kind) {
        Kind::Other => word(&device.device),
        kind => kind,
    }
}

/// A KVM leaves a mounted snapshot out of its list, and only its port tells of
/// one. Which it is stays unknown.
static UNLISTED: LazyLock<Device> = LazyLock::new(|| Device { kind: "mtp".into(), name: "The mounted snapshot".into(), status: "connected".into(), ..Default::default() });

pub fn connected(info: &DeviceInfo) -> impl Iterator<Item = &Device> {
    let listed = || info.devices.iter().filter(|d| d.status == "connected");
    let shares = info.usb_endpoints.as_ref().is_some_and(|port| port.functions.iter().any(|f| f.kind == "mtp"));
    listed().chain((shares && !listed().any(|d| kind(d) == Kind::Mtp)).then(|| &*UNLISTED))
}

pub fn find(info: &DeviceInfo, wanted: Kind) -> Option<&Device> {
    connected(info).find(|d| kind(d) == wanted)
}

/// What follows the colon, as in `rndis:auto`.
pub fn variant(device: &Device) -> &str {
    device.kind.split_once(':').map_or("", |(_, variant)| variant)
}

/// Whether the mouse moves by distances instead of being put in places.
pub fn is_relative(mouse: &Device) -> bool {
    mouse.kind.starts_with("mouse") || mouse.kind.starts_with("touchscreen")
}

pub fn keyboard() -> DeviceStart {
    DeviceStart { device: "keyboard".into(), keyboard_mode: Some(true), ..Default::default() }
}

pub fn mouse(relative: bool) -> DeviceStart {
    DeviceStart { device: "mouse".into(), kind: if relative { "mouse" } else { "absolute" }.into(), display_count: Some(1), ..Default::default() }
}

pub fn network(mode: &str) -> DeviceStart {
    DeviceStart { device: "rndis".into(), rndis_mode: mode.into(), ..Default::default() }
}

pub fn sound(version: &str) -> DeviceStart {
    DeviceStart { device: "usbaudio".into(), kind: version.into(), ..Default::default() }
}

pub fn drive(name: &str, mode: &str) -> DeviceStart {
    DeviceStart { device: "drive".into(), server: name.into(), drive_mode: mode.into(), ..Default::default() }
}

pub fn mtp(name: &str) -> DeviceStart {
    DeviceStart { device: "mtp".into(), server: name.into(), ..Default::default() }
}

/// The images that a KVM reads from this app, and how they were connected.
static SERVED: Mutex<BTreeMap<String, DeviceStart>> = Mutex::new(BTreeMap::new());

pub fn keep_served(name: &str, start: Option<DeviceStart>) {
    let mut served = lock(&SERVED);
    match start {
        Some(start) => served.insert(name.to_owned(), start),
        None => served.remove(name),
    };
}

/// The request that connected `device`, if it can be told.
fn again(device: &Device, on_kvm: bool) -> Option<DeviceStart> {
    if !on_kvm {
        return Some(DeviceStart {
            device: device.device.clone(),
            kind: device.kind.clone(),
            server: device.server.clone(),
            port: (device.port > 0).then_some(device.port),
            vendor_id: device.vendor_id.clone(),
            product_id: device.product_id.clone(),
            product_name: device.product_name.clone(),
            manufacturer: device.manufacturer.clone(),
            ..Default::default()
        });
    }
    let or = |default: &'static str| if variant(device).is_empty() { default } else { variant(device) }.to_owned();
    Some(match kind(device) {
        Kind::Keyboard => keyboard(),
        Kind::Mouse => mouse(is_relative(device)),
        Kind::Network => network(&or("auto")),
        Kind::Sound => sound(&or("uac1")),
        Kind::Gamepad => DeviceStart { device: "gamepad".into(), kind: or("directinput"), vendor_id: device.vendor_id.clone(), product_id: device.product_id.clone(), ..Default::default() },
        Kind::Mtp if std::ptr::eq(device, &*UNLISTED) => return None,
        Kind::Mtp => mtp(&device.name),
        // Where it is read from is not in the list. Of those of another client
        // nobody here knows.
        Kind::Drive if device.kind == "nbd" => return lock(&SERVED).get(&device.name).cloned(),
        Kind::Drive => drive(&device.name, &device.drive_mode),
        Kind::Other => return None,
    })
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Nothing,
    Add(Box<DeviceStart>),
    Replace(Vec<DeviceStart>),
}

/// How to get from what is connected to the same without the devices
/// `leaves` names, and with `comes`.
pub fn change(info: &DeviceInfo, leaves: impl Fn(&Device) -> bool, comes: Option<DeviceStart>) -> Result<Change, String> {
    let on_kvm = is_kvm(info);
    let (gone, stay): (Vec<_>, Vec<_>) = connected(info).partition(|d| leaves(d));
    if gone.is_empty() && comes.is_none() {
        return Ok(Change::Nothing);
    }
    if on_kvm && let Some(new) = &comes {
        // It has one of each of these, and a new one takes the old one's place.
        let single = matches!(new.device.as_str(), "keyboard" | "mouse" | "rndis" | "usbaudio");
        let same = |d: &&Device| kind(d) == kind(&Device { kind: new.device.clone(), ..Default::default() });
        if gone.is_empty() || single && gone.iter().all(same) {
            return Ok(Change::Add(Box::new(new.clone())));
        }
    }
    let mut wanted = Vec::with_capacity(stay.len() + 1);
    for device in stay {
        let name = [&device.name, &device.product_name, &device.device].into_iter().find(|n| !n.is_empty()).map_or("A device", |n| n.as_str());
        wanted.push(again(device, on_kvm).ok_or_else(|| if std::ptr::eq(device, &*UNLISTED) {
            format!("{name} would be lost. Unmount it first.")
        } else {
            format!("“{name}” was connected by another client and would be lost. Disconnect it there first.")
        })?);
    }
    wanted.extend(comes);
    Ok(Change::Replace(wanted))
}

/// What is connected afterwards.
pub async fn apply(agent: &AgentClient, change: Change) -> Result<DeviceInfo, ApiError> {
    match change {
        Change::Nothing => {}
        Change::Add(device) => agent.add_devices(&[*device]).await?,
        // An empty set is refused.
        Change::Replace(devices) if devices.is_empty() => agent.stop_all_devices().await?,
        Change::Replace(devices) => agent.replace_devices(&devices).await?,
    }
    agent.settled_devices().await
}

/// What a device takes of the KVM's USB port, if that is known.
pub fn cost(info: &DeviceInfo, device: &str) -> Option<EndpointCount> {
    info.usb_endpoints.as_ref()?.costs.get(device).cloned()
}

/// The same for a device of this computer, which the KVM makes one of its own
/// for. All of a sort share it.
pub fn uplink_cost(info: &DeviceInfo, needs: Takes) -> Option<EndpointCount> {
    let has = |kind: &str| info.usb_endpoints.as_ref().is_some_and(|port| port.functions.iter().any(|f| f.kind == kind));
    let name = if needs == Takes::MICROPHONE { "microphone" } else if needs == Takes::MIDI { "midi" } else { "uvc" };
    if has(name) {
        return None;
    }
    if needs == Takes::MICROPHONE {
        if has("usbaudio") {
            // It joins the sound card.
            return Some(EndpointCount { input: 1, output: 0 });
        }
        return cost(info, "microphone_alone").or_else(|| cost(info, name));
    }
    cost(info, name)
}

/// What is free of the KVM's USB port, when that is less than `cost`.
/// `replaces` is a kind whose share comes back first.
pub fn lacking(info: &DeviceInfo, cost: &EndpointCount, replaces: &str) -> Option<EndpointCount> {
    let port = info.usb_endpoints.as_ref()?;
    let back = port.functions.iter().filter(|f| !replaces.is_empty() && f.kind.starts_with(replaces));
    let (input, output) = back.fold((0, 0), |(i, o), f| (i + f.input, o + f.output));
    let free = EndpointCount {
        input: (port.budget.input + input).saturating_sub(port.used.input),
        output: (port.budget.output + output).saturating_sub(port.used.output),
    };
    (cost.input > free.input || cost.output > free.output).then_some(free)
}

/// "1 IN + 1 OUT"
pub fn endpoints(count: &EndpointCount) -> String {
    match (count.input, count.output) {
        (i, 0) => format!("{i} IN"),
        (0, o) => format!("{o} OUT"),
        (i, o) => format!("{i} IN + {o} OUT"),
    }
}

/// What a KVM may be to the machine. All but `Full` pass for an ordinary
/// keyboard and have nothing else on the port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    #[default]
    Full,
    KeyboardMouse,
    Tablet,
    KeyboardMouseSound,
}

impl Profile {
    pub const ALL: [Self; 4] = [Self::Full, Self::KeyboardMouse, Self::Tablet, Self::KeyboardMouseSound];

    pub fn id(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::KeyboardMouse => "high_emulate_kbm",
            Self::Tablet => "high_emulate_tablet",
            Self::KeyboardMouseSound => "high_emulate_kbm_audio",
        }
    }

    pub fn of(id: &str) -> Self {
        Self::ALL.into_iter().find(|p| p.id() == id).unwrap_or_default()
    }

    pub fn allows(self, kind: Kind) -> bool {
        match kind {
            Kind::Keyboard | Kind::Mouse => true,
            Kind::Sound => matches!(self, Self::Full | Self::KeyboardMouseSound),
            _ => self == Self::Full,
        }
    }

    /// The mouse it needs, when it needs a certain one.
    pub fn relative_mouse(self) -> Option<bool> {
        match self {
            Self::KeyboardMouse => Some(true),
            Self::Tablet => Some(false),
            Self::Full | Self::KeyboardMouseSound => None,
        }
    }
}

/// Older KVMs do not say which of their identities are tablets.
const TABLETS: [&str; 16] = [
    "perixx_peripad", "perixx_peripad_506", "veikk_a15_pro", "veikk_s640", "veikk_a30", "veikk_vk1060", "seenda_touchpad", "keymecher_mano",
    "protoarc_t1", "cirque_glidepoint", "adesso_easytouch", "cypress_touchpad", "elo_touch", "xppen_deco_pro", "huion_inspiroy", "wacom_intuos_pro",
];

fn is_tablet(identity: &UsbIdentity) -> bool {
    identity.absolute || TABLETS.contains(&identity.id.as_str())
}

/// The real devices this KVM can pass for, fitting for its mouse and sound.
pub fn identities(all: &UsbIdentityStatus, sound: bool, tablet: bool) -> Vec<&UsbIdentity> {
    if sound {
        // Keyboards with sound built in come first.
        let mut fitting: Vec<_> = all.identities.iter().filter(|i| !is_tablet(i)).collect();
        fitting.sort_by_key(|i| !i.audio);
        return fitting;
    }
    let plain = || all.identities.iter().filter(|i| !i.audio);
    let fitting: Vec<_> = plain().filter(|i| is_tablet(i) == tablet).collect();
    if fitting.is_empty() { plain().collect() } else { fitting }
}

/// The keyboard and sound identities a profile starts with: the ones chosen
/// if they fit, else the best this KVM has.
pub fn identity_for(profile: Profile, all: &UsbIdentityStatus) -> (String, String) {
    let best = |preferred: &[&str], sound, tablet, current: &str| {
        let fitting = identities(all, sound, tablet);
        let has = |id: &str| fitting.iter().any(|i| i.id == id);
        [current].iter().chain(preferred).find(|id| has(id)).map(|id| (*id).to_owned()).or_else(|| fitting.first().map(|i| i.id.clone())).unwrap_or_default()
    };
    match profile {
        Profile::Full => (all.kbm.clone(), all.audio.clone()),
        Profile::KeyboardMouse => (best(&["cherry_touchpad", "ms_aio_media", "rii_x8", "dell_km632", "lenovo_combo", "hp_km"], false, false, &all.kbm), String::new()),
        Profile::Tablet => (best(&["perixx_peripad", "veikk_a15_pro", "seenda_touchpad", "keymecher_mano", "cirque_glidepoint"], false, true, &all.kbm), String::new()),
        Profile::KeyboardMouseSound => (all.kbm.clone(), best(&["logitech_g510", "logitech_g110", "dell_kb216", "logitech_k120", "hp_business_slim"], true, false, &all.audio)),
    }
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::{EndpointUse, UsbEndpoints};

    use super::*;

    fn device(kind: &str, name: &str) -> Device {
        Device { kind: kind.into(), name: name.into(), status: "connected".into(), ..Default::default() }
    }

    fn info(os: &str, devices: Vec<Device>) -> DeviceInfo {
        DeviceInfo { agent_os: os.into(), devices, ..Default::default() }
    }

    fn names(change: Change) -> Vec<String> {
        let Change::Replace(all) = change else { panic!("{change:?}") };
        all.into_iter().map(|d| format!("{}/{}{}{}", d.device, d.kind, d.server, d.rndis_mode)).collect()
    }

    #[test]
    fn a_snapshot_that_is_not_listed_can_be_taken_away() {
        let mut have = info("usbridge", vec![device("keyboard", ""), device("absolute", "")]);
        let share = |d: &Device| kind(d) == Kind::Mtp;
        assert_eq!(change(&have, share, None), Ok(Change::Nothing));
        let functions = vec![EndpointUse { kind: "mtp".into(), input: 2, output: 1, ..Default::default() }];
        have.usb_endpoints = Some(UsbEndpoints { functions, ..Default::default() });
        assert_eq!(change(&have, share, None), Ok(Change::Replace(vec![keyboard(), mouse(false)])));
        assert_eq!(change(&have, share, Some(mtp("b"))), Ok(Change::Replace(vec![keyboard(), mouse(false), mtp("b")])), "in place of it, not beside it");
        // Something else may be added, but nothing that would lose it.
        assert!(matches!(change(&have, |_| false, Some(sound("uac2"))), Ok(Change::Add(_))));
        assert!(change(&have, |d| kind(d) == Kind::Keyboard, None).unwrap_err().contains("mounted snapshot"));
        have.devices.push(device("mtp", "data"));
        assert_eq!(connected(&have).filter(|d| share(d)).count(), 1);
    }

    #[test]
    fn a_computer_is_told_the_whole_set() {
        let pad = Device { device: "gamepad".into(), ..device("ds4", "Pad") };
        let mouse_on = Device { device: "mouse".into(), ..device("absolute", "") };
        let have = info("windows", vec![pad, mouse_on]);
        assert_eq!(names(change(&have, |_| false, Some(keyboard())).unwrap()), ["gamepad/ds4", "mouse/absolute", "keyboard/"]);
        assert_eq!(names(change(&have, |d| kind(d) == Kind::Mouse, None).unwrap()), ["gamepad/ds4"]);
        assert_eq!(change(&have, |d| kind(d) == Kind::Keyboard, None).unwrap(), Change::Nothing);
    }

    #[test]
    fn a_kvm_keeps_the_rest_by_itself_when_something_comes() {
        let have = info("USBridge OS", vec![device("keyboard:0", ""), device("mouse", ""), device("nbd", "other.iso")]);
        assert_eq!(change(&have, |_| false, Some(network("auto"))).unwrap(), Change::Add(Box::new(network("auto"))));
        assert_eq!(change(&have, |d| kind(d) == Kind::Mouse, Some(mouse(false))).unwrap(), Change::Add(Box::new(mouse(false))));
        assert!(change(&have, |d| kind(d) == Kind::Keyboard, None).unwrap_err().contains("other.iso"), "not silently disconnected");
    }

    #[test]
    fn what_stays_on_a_kvm_is_asked_for_as_it_was() {
        let cd = Device { drive_mode: "cdrom".into(), ..device("local", "a.iso") };
        let have = info("usbridge", vec![device("absolute:1", ""), device("rndis:wifirouter", ""), device("mtp", "data"), cd]);
        assert_eq!(names(change(&have, |d| kind(d) == Kind::Mtp, None).unwrap()), ["mouse/absolute", "rndis/wifirouter", "drive/a.iso"]);
        let Change::Replace(all) = change(&have, |d| d.name == "data", Some(mtp("data_1"))).unwrap() else { panic!() };
        assert_eq!((all[2].drive_mode.as_str(), all[3].server.as_str()), ("cdrom", "data_1"));
    }

    #[test]
    fn the_usb_port_can_be_full() {
        let count = |input, output| EndpointCount { input, output };
        let port = UsbEndpoints {
            budget: count(4, 4),
            used: count(3, 1),
            functions: vec![EndpointUse { kind: "usbaudio".into(), input: 0, output: 1, ..Default::default() }],
            costs: [("rndis".to_owned(), count(2, 1)), ("usbaudio_uac2".to_owned(), count(1, 4))].into(),
        };
        let full = DeviceInfo { usb_endpoints: Some(port), ..Default::default() };
        assert_eq!(cost(&full, "rndis"), Some(count(2, 1)));
        assert_eq!(lacking(&full, &count(2, 1), ""), Some(count(1, 3)));
        assert!(lacking(&full, &count(1, 4), "").is_some() && lacking(&full, &count(1, 4), "usbaudio").is_none());
        assert!(cost(&full, "unknown").is_none() && lacking(&DeviceInfo::default(), &count(2, 1), "").is_none());
        assert_eq!(endpoints(&count(2, 1)), "2 IN + 1 OUT");
    }

    #[test]
    fn devices_from_here_share_what_the_port_has() {
        let count = |input, output| EndpointCount { input, output };
        let with = |functions: &[&str]| {
            let functions = functions.iter().map(|kind| EndpointUse { kind: (*kind).into(), ..Default::default() }).collect();
            let costs = [("microphone_alone", count(2, 0)), ("microphone", count(3, 0)), ("midi", count(1, 1))].map(|(k, v)| (k.to_owned(), v)).into();
            DeviceInfo { usb_endpoints: Some(UsbEndpoints { functions, costs, ..Default::default() }), ..Default::default() }
        };
        assert_eq!(uplink_cost(&with(&[]), Takes::MICROPHONE), Some(count(2, 0)));
        assert_eq!(uplink_cost(&with(&["usbaudio"]), Takes::MICROPHONE), Some(count(1, 0)));
        assert_eq!((uplink_cost(&with(&[]), Takes::MIDI), uplink_cost(&with(&["midi"]), Takes::MIDI)), (Some(count(1, 1)), None));
        assert_eq!(uplink_cost(&with(&[]), Takes::CAMERA), None, "a KVM that does not say");
    }

    #[test]
    fn a_profile_brings_a_fitting_identity() {
        let identity = |id: &str, audio, absolute| UsbIdentity { id: id.into(), label: id.into(), audio, absolute };
        let mut all = UsbIdentityStatus {
            identities: vec![identity("dell_kb216", false, false), identity("logitech_g110", true, false), identity("pen", false, true), identity("veikk_s640", false, false)],
            kbm: "dell_kb216".into(),
            ..Default::default()
        };
        assert_eq!(identity_for(Profile::KeyboardMouse, &all), ("dell_kb216".into(), String::new()));
        assert_eq!(identity_for(Profile::Tablet, &all).0, "pen");
        assert_eq!(identity_for(Profile::KeyboardMouseSound, &all), ("dell_kb216".into(), "logitech_g110".into()));
        all.kbm = "veikk_s640".into();
        assert_eq!(identity_for(Profile::Tablet, &all).0, "veikk_s640", "a fitting choice stays");
        assert_eq!(Profile::of("from the future"), Profile::Full);
        assert!(!Profile::Tablet.allows(Kind::Drive) && Profile::Full.allows(Kind::Drive));
    }
}
