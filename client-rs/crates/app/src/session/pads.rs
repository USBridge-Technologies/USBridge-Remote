//! This computer's gamepads on their way to the machine. The machine says
//! which it was given; those are read here and sent with the stream.

use std::{collections::{BTreeMap, HashMap}, sync::{Arc, Mutex}};

use usbridge_core::{api::types::{Device, DeviceInfo, DeviceStart}, game};
use usbridge_stream::pads::{self, Capture, Pad, SUPPORTED, Shape};
use usbridge_usb::Found;

use crate::{app::{App, lock}, host::devices::{self, Kind}};

/// As many as the protocol has numbers for.
const MOST: usize = 16;
/// The pad drawn on the screen in Game Mode.
pub const TOUCH: &str = "touch";

/// Ways to connect one: as a pad the host makes, or on a KVM without that as
/// one of its own.
pub const VIRTUAL: [(&str, &str); 3] = [("mapx360", "Map Xbox 360"), ("dualshock4", "DualShock 4"), ("dualsense", "DualSense")];
pub const OWN: [(&str, &str); 2] = [("directinput", "DirectInput"), ("xinput", "XInput")];

pub fn modes(info: &DeviceInfo) -> &'static [(&'static str, &'static str)] {
    if devices::is_kvm(info) && !info.usb_broker { &OWN } else { &VIRTUAL }
}

/// Until another is chosen.
pub fn usual_mode(info: &DeviceInfo) -> usize {
    usize::from(modes(info).len() == OWN.len())
}

fn word(device: &Device) -> &str {
    let variant = devices::variant(device);
    if variant.is_empty() { &device.kind } else { variant }
}

pub fn mode(device: &Device, info: &DeviceInfo) -> usize {
    modes(info).iter().position(|(id, _)| *id == word(device)).unwrap_or_else(|| usual_mode(info))
}

/// Such a KVM has room for nothing else that the user holds.
pub fn is_alone(device: &DeviceStart) -> bool {
    device.device == "gamepad" && device.kind == "xinput"
}

pub fn has_lone_pad(info: &DeviceInfo) -> bool {
    modes(info).len() == OWN.len() && devices::find(info, Kind::Gamepad).is_some_and(|d| word(d) == "xinput")
}

pub fn start(pad: &Pad, info: &DeviceInfo, mode: usize) -> DeviceStart {
    let modes = modes(info);
    DeviceStart { device: "gamepad".into(), kind: modes[mode.min(modes.len() - 1)].0.into(), vendor_id: pad.vendor.clone(), product_id: pad.product.clone(), ..Default::default() }
}

/// The device that each pad is on the machine. A pad and a device that both
/// say what they are go together first: one that does not say it could be any.
pub fn matched<'a>(pads: &[Pad], info: &'a DeviceInfo) -> Vec<Option<&'a Device>> {
    let plain = |id: &str| id.trim().to_lowercase().trim_start_matches("0x").trim_start_matches('0').to_owned();
    let mut free: Vec<_> = devices::connected(info).filter(|d| devices::kind(d) == Kind::Gamepad).collect();
    let mut found = vec![None; pads.len()];
    let single = modes(info).len() == OWN.len();
    for exact in [true, false] {
        for (pad, found) in pads.iter().zip(&mut found).filter(|(_, f)| f.is_none()) {
            let here = [plain(&pad.vendor), plain(&pad.product)];
            let place = free.iter().position(|d| {
                let there = [plain(&d.vendor_id), plain(&d.product_id)];
                let known = |ids: &[String; 2]| ids.iter().all(|id| !id.is_empty());
                if exact { known(&here) && here == there } else { single || !known(&here) || !known(&there) }
            });
            *found = place.map(|p| free.remove(p));
        }
    }
    found
}

/// The numbers that the gamepads of one stream have at the host. One keeps
/// its number while it is there, and the lowest is given first.
#[derive(Debug, Default)]
pub struct Numbers([Option<(String, game::Pad)>; MOST]);

pub struct Told {
    pub number: u8,
    /// The host has not heard of it.
    pub new: bool,
    pub changed: bool,
}

impl Numbers {
    pub fn tell(&mut self, who: &str, state: game::Pad) -> Option<Told> {
        let of = |n: &Option<(String, _)>| n.as_ref().is_some_and(|(id, _)| id == who);
        let old = self.0.iter().position(of);
        let number = old.or_else(|| self.0.iter().position(Option::is_none))?;
        let before = self.0[number].replace((who.to_owned(), state));
        Some(Told { number: number as u8, new: old.is_none(), changed: before.is_none_or(|(_, before)| before != state) })
    }

    pub fn forget(&mut self, who: &str) -> Option<u8> {
        let number = self.0.iter().position(|n| n.as_ref().is_some_and(|(id, _)| id == who))?;
        self.0[number] = None;
        Some(number as u8)
    }

    pub fn owner(&self, number: u16) -> Option<&str> {
        self.0.get(usize::from(number))?.as_ref().map(|(id, _)| id.as_str())
    }

    /// A bit for each that is there.
    pub fn all(&self) -> u16 {
        self.0.iter().enumerate().filter(|(_, n)| n.is_some()).fold(0, |all, (i, _)| all | 1 << i)
    }
}

#[derive(Default)]
pub struct Pads {
    found: Mutex<Vec<Pad>>,
    wanted: Mutex<BTreeMap<String, Shape>>,
    /// Held while they are opened and closed, which takes a while.
    running: Mutex<HashMap<String, (Shape, Capture)>>,
}

pub fn found(app: &App) -> Vec<Pad> {
    lock(&app.pads.found).clone()
}

/// Asks the system anew what is connected.
pub async fn look(app: &Arc<App>) {
    if SUPPORTED && let Ok(found) = tokio::task::spawn_blocking(pads::list).await {
        *lock(&app.pads.found) = found;
    }
}

/// Which of the USB devices each pad is. Windows gives newer Xbox pads a
/// product of its own, so the last one left is told by that alone.
pub fn together(pads: &[Pad], all: &[Found]) -> Vec<Option<usize>> {
    let mut free: Vec<_> = (0..all.len()).filter(|i| all[*i].kind == usbridge_usb::Kind::Gamepad).collect();
    let mut found: Vec<_> = pads.iter().map(|pad| {
        let is = |i: &usize| pad.vendor == format!("0x{:04x}", all[*i].vendor) && pad.product == format!("0x{:04x}", all[*i].product);
        // Two of a kind cannot be told apart, nor need to be for a name.
        free.iter().position(is).map(|at| free.remove(at))
    }).collect();
    let mut left = pads.iter().zip(&mut found).filter(|(pad, f)| f.is_none() && pad.id.starts_with("xinput:")).map(|(_, f)| f);
    if let (Some(one), None, [only]) = (left.next(), left.next(), &free[..]) {
        *one = Some(*only);
    }
    found
}

/// With the names they have themselves, which Windows does not pass on.
pub fn named(mut pads: Vec<Pad>, all: &[Found]) -> Vec<Pad> {
    let which = together(&pads, all);
    for (pad, found) in pads.iter_mut().zip(which).filter_map(|(p, f)| Some((p, &all[f?]))) {
        pad.name = name(found).to_owned();
    }
    pads
}

/// Of a device that is part of the computer, its maker says little.
pub fn name(found: &Found) -> &str {
    if found.built_in && found.kind == usbridge_usb::Kind::Gamepad { "Built-in Gamepad" } else { &found.name }
}

fn shape(device: &Device) -> Shape {
    match word(device) {
        "dualshock4" => Shape::DualShock4,
        "dualsense" => Shape::DualSense,
        _ => Shape::Xbox,
    }
}

/// The machine said what it has.
pub fn follow(app: &Arc<App>, info: &DeviceInfo) {
    let found = found(app);
    let wanted = matched(&found, info).into_iter().zip(&found).filter_map(|(device, pad)| Some((pad.id.clone(), shape(device?)))).collect();
    *lock(&app.pads.wanted) = wanted;
    settle(app);
}

/// The stream runs: those the machine still has from before are read.
pub fn resume(app: &Arc<App>) {
    let Some(agent) = app.remote.target().and_then(|t| t.agent.clone()).filter(|_| SUPPORTED) else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        look(&app).await;
        if let Ok(info) = agent.device_info().await {
            follow(&app, &info);
        }
    });
}

/// The stream is over.
pub fn stop(app: &Arc<App>) {
    lock(&app.pads.wanted).clear();
    settle(app);
}

fn settle(app: &Arc<App>) {
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let mut running = lock(&app.pads.running);
        // Read under the lock: the last one to come has the last word.
        let wanted = if app.remote.media().is_some() { lock(&app.pads.wanted).clone() } else { BTreeMap::new() };
        running.retain(|id, (shape, capture)| {
            let stays = capture.runs() && wanted.get(id) == Some(shape);
            if !stays {
                pads::rumble(id, 0, 0);
            }
            stays
        });
        // Only now is nothing sent for them any more.
        if let Some(media) = app.remote.media() {
            media.keep_pads(|id| id == TOUCH || running.contains_key(id));
        }
        for (id, shape) in wanted {
            if running.contains_key(&id) {
                continue;
            }
            let (to, who) = (app.me(), id.clone());
            let sink = move |state: Option<pads::State>| {
                let Some(media) = to.upgrade().and_then(|app| app.remote.media()) else { return };
                match state {
                    Some(pads::State { buttons, triggers, left, right }) => media.pad(&who, shape, game::Pad { buttons, triggers, left, right }),
                    None => media.unplug_pad(&who),
                }
            };
            match Capture::start(&id, sink) {
                Some(capture) => {
                    tracing::info!(target: "pads", id, ?shape, "in use for the machine");
                    running.insert(id, (shape, capture));
                }
                None => tracing::warn!(target: "pads", id, "could not be read"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(id: &str, vendor: &str, product: &str) -> Pad {
        Pad { id: id.into(), name: id.into(), vendor: vendor.into(), product: product.into() }
    }

    fn info(os: &str, devices: &[(&str, &str, &str)]) -> DeviceInfo {
        let devices = devices.iter().map(|(kind, vendor, product)| Device { device: "gamepad".into(), kind: (*kind).into(), vendor_id: (*vendor).into(), product_id: (*product).into(), status: "connected".into(), ..Default::default() });
        DeviceInfo { agent_os: os.into(), devices: devices.collect(), ..Default::default() }
    }

    #[test]
    fn a_pad_is_found_among_the_devices_by_what_it_is() {
        let pads = [pad("nameless", "", ""), pad("raiju", "0x1532", "0x1007"), pad("xbox", "0x045e", "0x028e")];
        let kinds = |info: &DeviceInfo| matched(&pads, info).into_iter().map(|d| d.map(|d| d.kind.clone())).collect::<Vec<_>>();
        assert_eq!(kinds(&info("windows", &[("dualshock4", "1532", "1007")])), [None, Some("dualshock4".into()), None], "not the one that says nothing");
        assert_eq!(kinds(&info("windows", &[("mapx360", "", "")])), [Some("mapx360".into()), None, None]);
        assert_eq!(kinds(&info("windows", &[("mapx360", "1", "2")])), [Some("mapx360".into()), None, None]);
        let two = [pad("a", "0x1", "0x2"), pad("b", "0x1", "0x2")];
        assert!(matched(&two, &info("linux", &[("mapx360", "0x0001", "0x0002")])).iter().map(Option::is_some).eq([true, false]));
    }

    #[test]
    fn a_pad_has_the_name_of_its_usb_device() {
        let usb = |name: &str, vendor, product, built_in| Found { id: name.into(), name: name.into(), vendor, product, kind: usbridge_usb::Kind::Gamepad, built_in };
        let pads = vec![pad("xinput:0", "0x045e", "0x02ff"), pad("xinput:1", "0x045e", "0x028e"), pad("winmm:0", "0x054c", "0x0ce6")];
        let mut all = vec![usb("Game for windows", 0x045e, 0x028e, true), usb("Razer Wolverine V2", 0x1532, 0x0a29, false)];
        let names = |all: &[Found]| named(pads.clone(), all).into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(&all), ["Razer Wolverine V2", "Built-in Gamepad", "winmm:0"]);
        // With two of them it could be either.
        all.push(usb("Another", 0x1532, 0x0a14, false));
        assert_eq!(names(&all), ["xinput:0", "Built-in Gamepad", "winmm:0"]);
    }

    #[test]
    fn a_kvm_has_its_own_ways_unless_it_makes_virtual_pads() {
        let mut kvm = info("USBridge", &[("gamepad:xinput", "", "")]);
        assert_eq!((mode(&kvm.devices[0], &kvm), usual_mode(&kvm), has_lone_pad(&kvm)), (1, 1, true));
        let raiju = pad("p", "0x1532", "0x1007");
        assert!(is_alone(&start(&raiju, &kvm, 1)) && !is_alone(&start(&raiju, &kvm, 0)));
        kvm.usb_broker = true;
        assert_eq!((usual_mode(&kvm), has_lone_pad(&kvm), start(&raiju, &kvm, 2).kind.as_str()), (0, false, "dualsense"));
    }

    #[test]
    fn numbers_stay_while_others_come_and_go() {
        let mut numbers = Numbers::default();
        let state = game::Pad::default();
        let first = numbers.tell("a", state).unwrap();
        assert!(first.number == 0 && first.new && first.changed);
        assert_eq!(numbers.tell("b", state).unwrap().number, 1);
        assert_eq!((numbers.all(), numbers.forget("a"), numbers.all()), (0b11, Some(0), 0b10));
        let again = numbers.tell("b", state).unwrap();
        assert!(again.number == 1 && !again.new && !again.changed);
        assert_eq!(numbers.tell("c", state).unwrap().number, 0);
        assert_eq!((numbers.owner(1), numbers.owner(5), numbers.owner(99)), (Some("b"), None, None));
    }
}
