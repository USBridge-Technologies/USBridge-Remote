//! Wacom's tablets, made of descriptors read from real ones: Wacom's driver
//! wants to see every byte of them, which no system hands out.
//!
//! `ctl-4100.json` is one whole tablet. `wacom.json` has the report
//! descriptors of many, collected by linuxwacom/wacom-hid-descriptors.

use std::{collections::HashMap, sync::LazyLock};

use serde::Deserialize;

use crate::{Device, descriptors::Descriptors, hid::{Features, Hid, Interface, configuration}};

pub const VENDOR: u16 = 0x056a;
const FULL_SPEED: u32 = 2;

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
        Device::new(id, FULL_SPEED, self.0.known(), Box::new(self.0.clone()))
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
        assert!(!tablet.tell(&[0x77, 1, 2]) && !tablet.tell(&[0x10, 1]) && !tablet.tell(&[]) && !tablet.tell(&[0xdc]));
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
