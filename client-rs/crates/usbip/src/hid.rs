//! A tablet or the like that is not there: it describes itself like the real
//! one and tells what the real one told elsewhere.

use std::{collections::BTreeMap, sync::{Arc, Mutex}};

use crate::{Answer, Backend, Reply, Urb, descriptors::{Descriptors, Setup}, lock, now, queue::Queue};

const HID: u8 = 0x21;
const REPORT: u8 = 0x22;
const OUTPUT: u8 = 2;
const FEATURE: u8 = 3;
pub const FULL_SPEED: u32 = 2;
const REPORTS: usize = 16;
const LARGEST_PACKET: usize = 64;

/// One of the items a report descriptor is made of.
struct Item {
    kind: u8,
    value: usize,
    /// How many bytes the value took.
    length: usize,
}

/// Up to where the descriptor is cut off.
fn items(mut descriptor: &[u8]) -> impl Iterator<Item = Item> {
    std::iter::from_fn(move || {
        loop {
            let [head, rest @ ..] = descriptor else { return None };
            if *head == 0xfe {
                // A long item: nobody knows what is in it.
                let length = rest.first().map_or(0, |l| usize::from(*l) + 2);
                descriptor = rest.get(length..).unwrap_or_default();
                continue;
            }
            let length = [0, 1, 2, 4][usize::from(head & 3)];
            let (value, rest) = rest.split_at_checked(length)?;
            descriptor = rest;
            let value = value.iter().rev().fold(0, |value, byte| value << 8 | usize::from(*byte));
            // The kind of the item is in the bits between.
            return Some(Item { kind: head & 0xfc, value, length });
        }
    })
}

/// How long the reports are by number, without that number.
#[derive(Debug, Default, PartialEq)]
pub struct Sizes {
    pub input: BTreeMap<u8, usize>,
    pub feature: BTreeMap<u8, usize>,
}

impl Sizes {
    pub fn read(descriptor: &[u8]) -> Self {
        #[derive(Clone, Copy, Default)]
        struct Now {
            id: u8,
            size: usize,
            count: usize,
        }
        let (mut now, mut kept) = (Now::default(), Vec::new());
        let mut sizes = Self::default();
        for Item { kind, value, .. } in items(descriptor) {
            match kind {
                0x74 => now.size = value,
                0x84 => now.id = value as u8,
                0x94 => now.count = value,
                0xa4 => kept.push(now),
                0xb4 => now = kept.pop().unwrap_or(now),
                0x80 => *sizes.input.entry(now.id).or_default() += now.size.saturating_mul(now.count),
                0xb0 => *sizes.feature.entry(now.id).or_default() += now.size.saturating_mul(now.count),
                _ => {}
            }
        }
        // Until now in bits. No report is longer than its length can tell.
        for size in sizes.input.values_mut().chain(sizes.feature.values_mut()) {
            *size = size.div_ceil(8).min(usize::from(u16::MAX));
        }
        sizes
    }
}

/// What a device is for, by its report descriptor: usage page and usage of
/// the first of its collections, or of the one that is a gamepad.
pub fn usage(descriptor: &[u8]) -> Option<[u16; 2]> {
    const APPLICATION: usize = 1;
    let (mut page, mut first, mut depth) = (0, None, 0);
    let mut found: Vec<[u16; 2]> = Vec::new();
    for Item { kind, value, length } in items(descriptor) {
        match kind {
            0x04 => page = value as u16,
            // A long one has its page with it.
            0x08 => first = first.or(Some(if length == 4 { [(value >> 16) as u16, value as u16] } else { [page, value as u16] })),
            0xa0 => {
                found.extend(first.take().filter(|_| depth == 0 && value == APPLICATION));
                depth += 1;
            }
            0xc0 => (depth, first) = (usize::saturating_sub(depth, 1), None),
            0x80 | 0x90 | 0xb0 => first = None,
            _ => {}
        }
    }
    found.iter().find(|u| matches!(u, [1, 4 | 5])).or(found.first()).copied()
}

/// Feature reports with their numbers in front; None is one it refuses.
pub type Features = BTreeMap<u8, Option<Vec<u8>>>;

pub struct Interface {
    pub number: u8,
    pub descriptor: Vec<u8>,
    inputs: BTreeMap<u8, usize>,
    features: Mutex<Features>,
    endpoint: u8,
    reports: Queue,
}

impl Interface {
    /// Without `features` those it speaks of are there and empty.
    pub fn new(number: u8, descriptor: Vec<u8>, features: Option<Features>) -> Self {
        let sizes = Sizes::read(&descriptor);
        let empty = || sizes.feature.iter().map(|(id, size)| (*id, Some([vec![*id], vec![0; *size]].concat()))).collect();
        Self { number, descriptor, features: Mutex::new(features.unwrap_or_else(empty)), inputs: sizes.input, endpoint: 0, reports: Queue::new(REPORTS) }
    }

    fn longest(&self) -> usize {
        self.inputs.iter().map(|(id, size)| size + usize::from(*id != 0)).max().unwrap_or_default()
    }

    fn describe(&self) -> [u8; 9] {
        let [low, high] = (self.descriptor.len() as u16).to_le_bytes();
        [9, HID, 0x10, 1, 0, 1, REPORT, low, high]
    }

    /// The report, if it is one of this interface; sources may fill it up.
    fn own<'a>(&self, report: &'a [u8]) -> Option<&'a [u8]> {
        let id = report.first().filter(|id| **id != 0)?;
        report.get(..self.inputs.get(id)? + 1)
    }

    fn feature(&self, id: u8) -> Option<Vec<u8>> {
        lock(&self.features).get(&id).cloned().flatten()
    }

    /// Drivers choose how the device works by this, and read it back.
    fn set_feature(&self, id: u8, mut data: Vec<u8>) {
        if let Some(Some(value)) = lock(&self.features).get_mut(&id)
            && !data.is_empty()
        {
            if self.inputs.keys().any(|id| *id != 0) && data[0] != id {
                data.insert(0, id);
            }
            *value = data;
        }
    }
}

/// For a device that did not say how it is configured.
pub fn configuration(interfaces: &[Interface]) -> Vec<u8> {
    let [low, high] = (9 + interfaces.len() as u16 * 25).to_le_bytes();
    let mut all = vec![9, 2, low, high, interfaces.len() as u8, 1, 0, 0x80, 250];
    for (n, interface) in interfaces.iter().enumerate() {
        all.extend([9, 4, interface.number, 0, 1, 3, 0, 0, 0]);
        all.extend(interface.describe());
        all.extend([7, 5, 0x81 + n as u8, 3, interface.longest().clamp(8, LARGEST_PACKET) as u8, 0, 1]);
    }
    all
}

struct Shared {
    known: Descriptors,
    interfaces: Vec<Interface>,
}

#[derive(Clone)]
pub struct Hid(Arc<Shared>);

impl Hid {
    pub fn new(known: Descriptors, mut interfaces: Vec<Interface>) -> Self {
        for (number, endpoint) in known.incoming() {
            if let Some(interface) = interfaces.iter_mut().find(|i| i.number == number) {
                interface.endpoint = endpoint;
            }
        }
        Self(Arc::new(Shared { known, interfaces }))
    }

    pub fn known(&self) -> &Descriptors {
        &self.0.known
    }

    /// Sets a feature report of one byte, where there is such a one.
    pub fn choose(&self, id: u8, value: u8) {
        for interface in self.0.interfaces.iter().filter(|i| i.feature(id).is_some_and(|f| f.len() == 2)) {
            interface.set_feature(id, vec![id, value]);
        }
    }

    pub fn usage(&self) -> [u16; 2] {
        self.0.interfaces.iter().find_map(|i| usage(&i.descriptor)).unwrap_or_default()
    }

    /// All that a driver asks, for a streamer that makes the device anew
    /// (`virtual_rawhid.rs` there has the format).
    pub fn model(&self) -> Vec<u8> {
        let Shared { known, interfaces } = &*self.0;
        let blob = |all: &mut Vec<u8>, data: &[u8]| {
            all.extend((data.len() as u16).to_le_bytes());
            all.extend(data);
        };
        let ask = |value: u16| known.answer(Setup { kind: 0x80, request: 6, value, index: 0 });
        let mut all = b"UBH1".to_vec();
        // Vendor, product and release are in the same order there.
        all.extend(known.device.get(8..14).unwrap_or(&[0; 6]));
        all.extend([FULL_SPEED as u8, 0x80 | interfaces.first().map_or(0, |i| i.endpoint)]);
        blob(&mut all, &known.device);
        blob(&mut all, &known.configuration);
        let strings: Vec<_> = (1..=known.strings.len() as u16).filter_map(|n| Some((n as u8, ask(0x0300 | n)?))).collect();
        all.push(strings.len() as u8);
        for (number, text) in strings {
            all.push(number);
            blob(&mut all, &text);
        }
        all.push(interfaces.len() as u8);
        for interface in interfaces {
            all.push(interface.number);
            blob(&mut all, &interface.descriptor);
        }
        let features: Vec<_> = interfaces.iter().flat_map(|i| lock(&i.features).iter().filter_map(|(id, value)| Some((i.number, *id, value.clone()?))).collect::<Vec<_>>()).collect();
        all.extend((features.len() as u16).to_le_bytes());
        for (interface, id, value) in features {
            all.extend([interface, FEATURE, id]);
            blob(&mut all, &value);
        }
        all
    }

    fn find<'a>(&self, report: &'a [u8]) -> Option<(&Interface, &'a [u8])> {
        let own = |report| self.0.interfaces.iter().find_map(|i| Some((i, i.own(report)?)));
        // Under Wacom's own driver for Windows they come wrapped.
        own(report).or_else(|| own(report.strip_prefix(&[0xdc])?))
    }

    /// The report as the device tells it, with the address of the endpoint
    /// it does so at.
    pub fn unwrap<'a>(&self, report: &'a [u8]) -> Option<(u8, &'a [u8])> {
        self.find(report).map(|(interface, report)| (0x80 | interface.endpoint, report))
    }

    /// Passes on what the real one told. False if this one cannot tell that.
    pub fn tell(&self, report: &[u8]) -> bool {
        let found = self.find(report);
        if let Some((interface, report)) = found {
            interface.reports.push(report.to_vec());
        }
        found.is_some()
    }

    fn interface(&self, number: u16) -> Option<&Interface> {
        let all = &self.0.interfaces;
        // Some drivers do not care if there is only one.
        all.iter().find(|i| i.number == number as u8).or_else(|| all.first().filter(|_| all.len() == 1))
    }

    fn control(&self, urb: Urb) -> Option<Vec<u8>> {
        let setup = Setup::from(&urb);
        let [kind, id] = setup.value.to_be_bytes();
        match (setup.kind, setup.request, setup.descriptor()) {
            (_, _, Some((HID, _))) => Some(self.interface(setup.index)?.describe().into()),
            (_, _, Some((REPORT, _))) => Some(self.interface(setup.index)?.descriptor.clone()),
            (0x21, 9, _) if matches!(kind, OUTPUT | FEATURE) => {
                if kind == FEATURE {
                    self.interface(setup.index)?.set_feature(id, urb.data);
                }
                Some(Vec::new())
            }
            // How often to repeat, and which protocol: only one there is.
            (0x21, 10 | 11, _) => Some(Vec::new()),
            (0xa1, 1, _) if kind == FEATURE => self.interface(setup.index)?.feature(id),
            (0xa1, 2, _) => Some(vec![0]),
            (0xa1, 3, _) => Some(vec![1]),
            _ => self.0.known.answer(setup),
        }
    }
}

impl Backend for Hid {
    fn submit(&self, urb: Urb) -> Answer {
        let most = urb.length;
        if urb.endpoint == 0 {
            return now(self.control(urb).map_or_else(Reply::stall, |data| Reply::data(data, most)));
        }
        let Some(at) = self.0.interfaces.iter().position(|i| i.endpoint == urb.endpoint).filter(|_| urb.to_host) else { return now(Reply::stall()) };
        let shared = self.0.clone();
        Box::pin(async move { Reply::data(shared.interfaces[at].reports.next().await, most) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_reports() {
        // Report 1: 3 bits and 5 bits of input; report 2: 2 bytes of feature
        // in a pushed state.
        let descriptor = [0x85, 1, 0x75, 1, 0x95, 3, 0x81, 2, 0x95, 5, 0x81, 3, 0xa4, 0x85, 2, 0x75, 8, 0x95, 2, 0xb1, 2, 0xb4, 0x95, 1, 0x81, 2, 0xfe, 1, 0, 9, 0x81, 2];
        let sizes = Sizes::read(&descriptor);
        assert_eq!(sizes, Sizes { input: [(1, 2)].into(), feature: [(2, 2)].into() });
        assert_eq!(Sizes::read(&[0x95]), Sizes::default());
    }

    #[test]
    fn knows_what_a_device_is_for() {
        let mouse = [5, 1, 9, 2, 0xa1, 1, 9, 1, 0xa1, 0, 0xc0, 0xc0];
        let pad = [5, 1, 9, 5, 0xa1, 1, 0xc0];
        let pen = [6, 0x0d, 0xff, 9, 1, 0xa1, 1, 0xc0];
        assert_eq!((usage(&mouse), usage(&pen), usage(&[])), (Some([1, 2]), Some([0xff0d, 1]), None));
        assert_eq!(usage(&[mouse.as_slice(), &pad].concat()), Some([1, 5]));
        assert_eq!(usage(&[0x0b, 2, 0, 0x0d, 0, 0xa1, 1]), Some([0x0d, 2]));
    }
}
