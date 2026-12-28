//! How a USB device describes itself.

use crate::Urb;

const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const STRING: u8 = 3;
const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;

/// The start of a control request.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    /// Direction, type and receiver.
    pub kind: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
}

impl From<&Urb> for Setup {
    fn from(urb: &Urb) -> Self {
        let [kind, request, a, b, c, d, ..] = urb.setup;
        Self { kind, request, value: u16::from_le_bytes([a, b]), index: u16::from_le_bytes([c, d]) }
    }
}

impl Setup {
    /// Which descriptor is wanted: its type and number.
    pub fn descriptor(self) -> Option<(u8, u8)> {
        (matches!(self.kind, 0x80 | 0x81) && self.request == 6).then_some(((self.value >> 8) as u8, self.value as u8))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Descriptors {
    pub device: Vec<u8>,
    pub configuration: Vec<u8>,
    /// From number 1 on.
    pub strings: Vec<String>,
}

fn string(text: &str) -> Vec<u8> {
    // The length has to fit into one byte.
    let text: Vec<u8> = text.encode_utf16().take(126).flat_map(u16::to_le_bytes).collect();
    [vec![text.len() as u8 + 2, STRING], text].concat()
}

/// The descriptors in a configuration, one after the other.
pub fn each(mut configuration: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = usize::from(*configuration.first()?);
        if length < 2 || length > configuration.len() {
            return None;
        }
        let (first, rest) = configuration.split_at(length);
        configuration = rest;
        Some(first)
    })
}

impl Descriptors {
    /// The device descriptor of something made up.
    pub fn device(vendor: u16, product: u16, release: u16, class: [u8; 3], packet: u8, strings: [u8; 3]) -> Vec<u8> {
        let ([v0, v1], [p0, p1], [r0, r1]) = (vendor.to_le_bytes(), product.to_le_bytes(), release.to_le_bytes());
        let ([a, b, c], [d, e, f]) = (class, strings);
        vec![18, DEVICE, 0, 2, a, b, c, packet, v0, v1, p0, p1, r0, r1, d, e, f, 1]
    }

    /// Leaves only these interfaces. Drivers would wait for the others.
    pub fn keep(&mut self, interfaces: &[u8]) {
        const ASSOCIATION: u8 = 11;
        let mut kept: Vec<u8> = Vec::with_capacity(self.configuration.len());
        let (mut keeps, mut count) = (true, 0);
        for descriptor in each(&self.configuration) {
            match descriptor {
                [_, INTERFACE, number, setting, ..] => {
                    keeps = interfaces.contains(number);
                    count += u8::from(keeps && *setting == 0);
                }
                // Of several, from one on.
                [_, ASSOCIATION, first, many, ..] => {
                    if (*first..first.saturating_add(*many)).all(|n| interfaces.contains(&n)) {
                        kept.extend(descriptor);
                    }
                    keeps = false;
                    continue;
                }
                _ => {}
            }
            if keeps {
                kept.extend(descriptor);
            }
        }
        let length = kept.len() as u16;
        if let [_, _, low, high, interfaces, ..] = kept.as_mut_slice() {
            ([*low, *high], *interfaces) = (length.to_le_bytes(), count);
        }
        self.configuration = kept;
    }

    pub fn interfaces(&self) -> Vec<[u8; 3]> {
        each(&self.configuration).filter(|d| d[1] == INTERFACE && d.len() >= 9 && d[3] == 0).map(|d| [d[5], d[6], d[7]]).collect()
    }

    /// Where interfaces tell what happens: interface and endpoint.
    pub fn incoming(&self) -> Vec<(u8, u8)> {
        let mut now = 0;
        let mut found = Vec::new();
        for descriptor in each(&self.configuration) {
            match descriptor {
                [_, INTERFACE, number, ..] => now = *number,
                [_, ENDPOINT, address, ..] if address & 0x80 != 0 => found.push((now, address & 0x7f)),
                _ => {}
            }
        }
        found
    }

    /// What every device answers. None if it knows nothing of it.
    pub fn answer(&self, setup: Setup) -> Option<Vec<u8>> {
        if let Some((kind, number)) = setup.descriptor() {
            return match (kind, number) {
                (DEVICE, _) => Some(self.device.clone()),
                (CONFIGURATION, _) => Some(self.configuration.clone()),
                // The languages: English.
                (STRING, 0) => Some(vec![4, STRING, 9, 4]),
                (STRING, n) => self.strings.get(usize::from(n) - 1).filter(|s| !s.is_empty()).map(|s| string(s)),
                _ => None,
            };
        }
        match (setup.kind, setup.request) {
            // Address, configuration, interface, features: nothing to do.
            (0..=2, _) => Some(Vec::new()),
            (0x80..=0x82, 0) => Some(vec![0, 0]),
            (0x80, 8) => Some(vec![1]),
            (0x81, 10) => Some(vec![0]),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn control(kind: u8, request: u8, value: u16, index: u16, length: u16) -> Urb {
        let ([a, b], [c, d], [e, f]) = (value.to_le_bytes(), index.to_le_bytes(), length.to_le_bytes());
        Urb { setup: [kind, request, a, b, c, d, e, f], length: length.into(), to_host: kind & 0x80 != 0, ..Urb::default() }
    }

    #[test]
    fn answers_what_every_device_does() {
        let known = Descriptors { device: vec![1; 18], configuration: vec![2; 9], strings: vec!["Ö".into(), String::new()] };
        let ask = |kind, request, value| known.answer(Setup::from(&control(kind, request, value, 0, 255)));
        assert_eq!(ask(0x80, 6, 0x0100).unwrap(), [1; 18]);
        assert_eq!(ask(0x80, 6, 0x0301).unwrap(), [4, 3, 0xd6, 0]);
        assert_eq!((ask(0x80, 6, 0x0302), ask(0x80, 6, 0x03ee), ask(0x80, 6, 0x0600)), (None, None, None));
        assert!(ask(0, 9, 1).unwrap().is_empty());
        assert_eq!(ask(0x80, 8, 0).unwrap(), [1]);
        assert_eq!(ask(0xa1, 1, 0), None);
        assert_eq!(string(&"x".repeat(300)).len(), 254);
    }

    #[test]
    fn interfaces_can_be_left_out() {
        let head = |length, count| vec![9, 2, length, 0, count, 1, 0, 0x80, 50];
        let association = [8, 11, 0, 2, 1, 0, 0, 0];
        let interface = |number, setting| vec![9, 4, number, setting, 1, 3, 0, 0, 0, 7, 5, 0x81 + number, 3, 8, 0, 1];
        let all = [head(97, 3), association.into(), interface(0, 0), interface(1, 0), interface(1, 1), interface(2, 0), vec![9, 0x21, 1, 1, 0, 1, 0x22, 50, 0], ].concat();
        let kept = |numbers: &[u8]| {
            let mut known = Descriptors { configuration: all.clone(), ..Descriptors::default() };
            known.keep(numbers);
            known.configuration
        };
        assert_eq!(kept(&[1]), [head(41, 1), interface(1, 0), interface(1, 1)].concat());
        assert_eq!(kept(&[0, 1]), [head(65, 2), association.into(), interface(0, 0), interface(1, 0), interface(1, 1)].concat());
        assert_eq!(kept(&[2]), [head(34, 1), interface(2, 0), vec![9, 0x21, 1, 1, 0, 1, 0x22, 50, 0]].concat());
    }

    #[test]
    fn a_broken_configuration_ends_the_walk() {
        assert_eq!(each(&[3, 1, 0, 0, 5]).count(), 1);
        assert_eq!(each(&[3, 1, 0, 9, 5]).count(), 1);
    }
}
