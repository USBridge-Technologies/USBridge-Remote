//! Wacom's tablets, made of descriptors read from real ones: Wacom's driver
//! wants to see every byte of them, which no system hands out.
//!
//! `ctl-4100.json` is one whole tablet. `wacom.json` has the report
//! descriptors of many, collected by linuxwacom/wacom-hid-descriptors.

use std::{collections::HashMap, sync::LazyLock};

use serde::Deserialize;

use crate::{Device, descriptors::Descriptors, hid::{FULL_SPEED, Features, Hid, Interface, configuration}};

pub const VENDOR: u16 = 0x056a;
const MODE: u8 = 2;
const TABLET_MODE: u8 = 2;

#[derive(Deserialize)]
struct Known {
    interfaces: Vec<Part>,
}

#[derive(Deserialize)]
struct Part {
    number: u8,
    #[serde(deserialize_with = "hex::deserialize")]
    report_desc: Vec<u8>,
}

#[derive(Deserialize)]
struct Whole {
    pid: u16,
    #[serde(deserialize_with = "hex::deserialize")]
    device_desc: Vec<u8>,
    #[serde(deserialize_with = "hex::deserialize")]
    config_desc: Vec<u8>,
    manufacturer: String,
    product: String,
    serial: String,
    #[serde(deserialize_with = "hex::deserialize")]
    report_desc: Vec<u8>,
    /// By number; what is not hexadecimal is an error the tablet gave.
    features: HashMap<String, String>,
}

/// By product number in hexadecimal.
static KNOWN: LazyLock<HashMap<String, Known>> = LazyLock::new(|| serde_json::from_str(include_str!("../data/wacom.json")).expect("our own file"));
static WHOLE: LazyLock<Whole> = LazyLock::new(|| serde_json::from_str(include_str!("../data/ctl-4100.json")).expect("our own file"));

/// Whether there is a [`Tablet`] of this one.
pub fn is_known(vendor: u16, product: u16) -> bool {
    vendor == VENDOR && (product == WHOLE.pid || KNOWN.contains_key(&format!("{product:04X}")))
}

/// A tablet; clones are the same one.
#[derive(Clone)]
pub struct Tablet(Hid);

impl Tablet {
    /// None if nobody read the descriptors of this one.
    pub fn new(vendor: u16, product: u16, name: &str) -> Option<Self> {
        if vendor != VENDOR {
            return None;
        }
        if product == WHOLE.pid {
            return Some(Self::whole(&WHOLE));
        }
        let known = KNOWN.get(&format!("{product:04X}"))?;
        let interfaces: Vec<_> = known.interfaces.iter().map(|p| Interface::new(p.number, p.report_desc.clone(), None)).collect();
        let known = Descriptors {
            device: Descriptors::device(vendor, product, 0, [0; 3], 64, [0, if name.is_empty() { 0 } else { 2 }, 0]),
            configuration: configuration(&interfaces),
            strings: vec![String::new(), name.into()],
        };
        Some(Self(Hid::new(known, interfaces)))
    }

    fn whole(tablet: &Whole) -> Self {
        let features: Features = tablet.features.iter().filter_map(|(id, value)| Some((id.parse().ok()?, hex::decode(value).ok()))).collect();
        let known = Descriptors {
            device: tablet.device_desc.clone(),
            configuration: tablet.config_desc.clone(),
            strings: [&tablet.manufacturer, &tablet.product, &tablet.serial].map(Clone::clone).into(),
        };
        Self(Hid::new(known, vec![Interface::new(0, tablet.report_desc.clone(), Some(features))]))
    }

    pub fn device(&self, id: &str) -> Device {
        Device::new(id, FULL_SPEED, self.0.known(), Box::new(self.0.clone())).used_for(self.0.usage())
    }

    pub fn known(&self) -> &Descriptors {
        self.0.known()
    }

    /// For a streamer that makes the tablet anew, see [`Hid::model`].
    pub fn model(&self) -> Vec<u8> {
        // Drivers first switch a tablet from being a mouse to being itself.
        self.0.choose(MODE, TABLET_MODE);
        self.0.model()
    }

    /// As the tablet itself tells it, with the address of the endpoint.
    pub fn unwrap<'a>(&self, report: &'a [u8]) -> Option<(u8, &'a [u8])> {
        self.0.unwrap(report)
    }

    /// Passes on a report of the real tablet, its number first. False if this
    /// one has no such report.
    pub fn tell(&self, report: &[u8]) -> bool {
        self.0.tell(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Backend, DONE, STALL, Urb, descriptors::{each, tests::control}};

    async fn ask(tablet: &Tablet, urb: Urb) -> Result<Vec<u8>, i32> {
        let reply = tablet.0.submit(urb).await;
        if reply.status == DONE { Ok(reply.data) } else { Err(reply.status) }
    }

    #[tokio::test]
    async fn the_whole_one_answers_what_wacoms_driver_asks() {
        let tablet = Tablet::new(VENDOR, 0x0374, "ignored").unwrap();
        let feature = async |id: u16, length| ask(&tablet, control(0xa1, 1, 0x0300 | id, 0, length)).await;
        assert_eq!(feature(0x14, 14).await.unwrap(), b"\x141EH00R2017722");
        assert_eq!(feature(0x07, 16).await.unwrap()[..4], [7, 1, 0, 0x11]);
        assert_eq!(feature(0xd0, 9).await, Err(STALL));
        // The way it works is chosen and read back.
        let choose = Urb { data: vec![2, 1], ..control(0x21, 9, 0x0302, 0, 2) };
        assert_eq!(ask(&tablet, choose).await, Ok(vec![]));
        assert_eq!(feature(2, 2).await.unwrap(), [2, 1]);
        // What the real one refuses stays refused.
        ask(&tablet, Urb { data: vec![21, 1], ..control(0x21, 9, 0x0315, 0, 2) }).await.unwrap();
        assert_eq!(feature(21, 9).await, Err(STALL));
    }

    #[tokio::test]
    async fn passes_on_the_pen() {
        let tablet = Tablet::new(VENDOR, 0x0374, "").unwrap();
        let mut pen = vec![0; 27];
        (pen[0], pen[1]) = (0x10, 0x61);
        let mut wrapped = [vec![0xdc], pen.clone()].concat();
        wrapped.resize(193, 0);
        for report in [&pen, &wrapped] {
            assert!(tablet.tell(report));
            let poll = Urb { endpoint: 1, to_host: true, length: 64, ..Urb::default() };
            assert_eq!(ask(&tablet, poll).await.unwrap(), pen);
        }
        assert_eq!(tablet.unwrap(&wrapped_pen()), Some((0x81, &wrapped_pen()[1..28])));
        assert!(!tablet.tell(&[0x77, 1, 2]) && !tablet.tell(&[0x10, 1]) && !tablet.tell(&[]) && !tablet.tell(&[0xdc]));
    }

    fn wrapped_pen() -> Vec<u8> {
        let mut report = vec![0; 193];
        (report[0], report[1], report[2]) = (0xdc, 0x10, 0x61);
        report
    }

    /// Reads it the way the streamer does.
    #[test]
    fn has_a_model_for_the_streamer() {
        struct Rest<'a>(&'a [u8]);
        impl<'a> Rest<'a> {
            fn take(&mut self, n: usize) -> &'a [u8] {
                let (head, rest) = self.0.split_at(n);
                self.0 = rest;
                head
            }
            fn blob(&mut self) -> &'a [u8] {
                let n = self.take(2);
                self.take(u16::from_le_bytes([n[0], n[1]]).into())
            }
        }
        for product in KNOWN.keys() {
            let tablet = Tablet::new(VENDOR, u16::from_str_radix(product, 16).unwrap(), "Tablet").unwrap();
            assert!(matches!(tablet.0.usage()[0], 0x0d | 0xff0d | 0xff00 | 1), "{product}: {:x?}", tablet.0.usage());
            let model = tablet.model();
            let mut rest = Rest(&model);
            assert_eq!(rest.take(6), b"UBH1\x6a\x05");
            rest.take(5);
            assert_ne!(rest.take(1)[0] & 0x0f, 0);
            assert_eq!((rest.blob(), rest.blob()), (tablet.known().device.as_slice(), tablet.known().configuration.as_slice()));
            for _ in 0..rest.take(1)[0] {
                rest.take(1);
                assert_eq!(rest.blob()[1], 3);
            }
            let interfaces = rest.take(1)[0];
            assert!(interfaces > 0);
            for _ in 0..interfaces {
                rest.take(1);
                rest.blob();
            }
            let many = rest.take(2);
            for _ in 0..u16::from_le_bytes([many[0], many[1]]) {
                let id = rest.take(3)[2];
                assert_eq!(rest.blob()[0], id);
            }
            assert!(rest.0.is_empty(), "{product}");
        }
    }

    #[tokio::test]
    async fn all_known_ones_are_sound() {
        assert!(KNOWN.len() > 50);
        for (product, known) in KNOWN.iter().filter(|(product, _)| *product != "0374") {
            let tablet = Tablet::new(VENDOR, u16::from_str_radix(product, 16).unwrap(), "Tablet").unwrap();
            let configuration = ask(&tablet, control(0x80, 6, 0x0200, 0, 4095)).await.unwrap();
            assert_eq!(usize::from(u16::from_le_bytes([configuration[2], configuration[3]])), configuration.len());
            let told: Vec<_> = each(&configuration).filter(|d| d[1] == 0x21).map(|d| usize::from(u16::from_le_bytes([d[7], d[8]]))).collect();
            assert_eq!(told, known.interfaces.iter().map(|i| i.report_desc.len()).collect::<Vec<_>>(), "{product}");
            for part in &known.interfaces {
                assert_eq!(ask(&tablet, control(0x81, 6, 0x2200, part.number.into(), 4095)).await.unwrap(), part.report_desc);
            }
            assert_eq!(ask(&tablet, control(0x80, 6, 0x0302, 0, 255)).await.unwrap().len(), 14);
        }
        assert!(Tablet::new(VENDOR, 0xffff, "").is_none() && Tablet::new(1, 0x0374, "").is_none());
    }
}
