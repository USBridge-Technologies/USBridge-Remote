//! An Xbox 360 controller that is not there. Every system and every game
//! knows this one.

use std::sync::{Arc, Mutex};

use crate::{Answer, Backend, Device, Reply, descriptors::{Descriptors, Setup}, lock, now, queue::Queue};

const VENDOR: u16 = 0x045e;
const PRODUCT: u16 = 0x028e;
const RELEASE: u16 = 0x0114;
const REPORTS: usize = 8;
const FULL_SPEED: u32 = 2;

/// Sticks and triggers as in XInput: up is positive.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct State {
    pub buttons: u16,
    pub triggers: [u8; 2],
    /// Left x and y, right x and y.
    pub sticks: [i16; 4],
}

impl State {
    pub const SIZE: usize = 12;

    /// As clients in a browser send it.
    pub fn read(wire: &[u8; Self::SIZE]) -> Self {
        let word = |at: usize| u16::from_le_bytes([wire[at], wire[at + 1]]);
        Self { buttons: word(0), triggers: [wire[2], wire[3]], sticks: [4, 6, 8, 10].map(|at| word(at).cast_signed()) }
    }

    fn report(self) -> Vec<u8> {
        let mut report = vec![0, 20];
        report.extend(self.buttons.to_le_bytes());
        report.extend(self.triggers);
        report.extend(self.sticks.iter().flat_map(|s| s.to_le_bytes()));
        report.resize(20, 0);
        report
    }
}

/// Every byte as a real one has it: the drivers look closely.
fn configuration() -> Vec<u8> {
    let endpoint = |address: u8, interval: u8| [7, 5, address, 3, 32, 0, interval];
    let mut all = vec![9, 2, 0, 0, 4, 1, 0, 0xa0, 250];
    all.extend([9, 4, 0, 0, 2, 0xff, 0x5d, 1, 0]);
    all.extend([0x11, 0x21, 0, 1, 1, 0x25, 0x81, 0x14, 0, 0, 0, 0, 0x13, 1, 8, 0, 0]);
    all.extend([endpoint(0x81, 4), endpoint(0x01, 8)].concat());
    all.extend([9, 4, 1, 0, 4, 0xff, 0x5d, 3, 0]);
    all.extend([0x1b, 0x21, 0, 1, 1, 1, 0x82, 0x40, 1, 2, 0x20, 0x16, 0x83, 0, 0, 0, 0, 0, 0, 0x16, 3, 0, 0, 0, 0, 0, 0]);
    all.extend([endpoint(0x82, 2), endpoint(0x02, 4), endpoint(0x83, 64), endpoint(0x03, 16)].concat());
    all.extend([9, 4, 2, 0, 1, 0xff, 0x5d, 2, 0]);
    all.extend([9, 0x21, 0, 1, 1, 0x22, 0x84, 7, 0]);
    all.extend(endpoint(0x84, 16));
    all.extend([9, 4, 3, 0, 0, 0xff, 0xfd, 0x13, 4]);
    all.extend([6, 0x41, 0, 1, 1, 3]);
    all[2] = all.len() as u8;
    all
}

struct Shared {
    known: Descriptors,
    last: Mutex<State>,
    reports: Queue,
}

/// The hands on it. Clones are the same controller.
#[derive(Clone)]
pub struct Gamepad(Arc<Shared>);

impl Gamepad {
    pub fn new(serial: &str) -> Self {
        let known = Descriptors {
            device: Descriptors::device(VENDOR, PRODUCT, RELEASE, [0xff; 3], 8, [1, 2, 3]),
            configuration: configuration(),
            strings: ["©Microsoft Corporation", "Controller", serial, "Xbox Security Method 3, Version 1.00, © 2005 Microsoft Corporation. All rights reserved."].map(Into::into).into(),
        };
        let shared = Shared { known, last: Mutex::default(), reports: Queue::new(REPORTS) };
        shared.reports.push(State::default().report());
        Self(Arc::new(shared))
    }

    /// For the wire, under this name.
    pub fn device(&self, id: &str) -> Device {
        Device::new(id, FULL_SPEED, &self.0.known, Box::new(self.clone()))
    }

    pub fn set(&self, state: State) {
        let mut last = lock(&self.0.last);
        if *last != state {
            *last = state;
            self.0.reports.push(state.report());
        }
    }
}

impl Backend for Gamepad {
    fn submit(&self, urb: crate::Urb) -> Answer {
        match (urb.endpoint, urb.to_host) {
            (0, _) => now(self.0.known.answer(Setup::from(&urb)).map_or_else(Reply::stall, |data| Reply::data(data, urb.length))),
            (1, true) => {
                let shared = self.0.clone();
                Box::pin(async move { Reply::data(shared.reports.next().await, urb.length) })
            }
            // Headset and the like: silent, but there.
            (_, true) => Box::pin(std::future::pending()),
            // Rumble and lights, which a browser is not told of.
            (_, false) => now(Reply::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;
    use crate::{STALL, Urb, descriptors::{each, tests::control}};

    #[test]
    fn describes_itself_like_a_real_one() {
        let all = configuration();
        assert_eq!((all.len(), usize::from(all[2])), (153, 153));
        assert_eq!(each(&all).map(<[u8]>::len).sum::<usize>(), 153);
        let known = Gamepad::new("1").0.known.clone();
        assert_eq!(known.interfaces(), [[0xff, 0x5d, 1], [0xff, 0x5d, 3], [0xff, 0x5d, 2], [0xff, 0xfd, 0x13]]);
        assert_eq!(known.incoming(), [(0, 1), (1, 2), (1, 3), (2, 4)]);
    }

    #[test]
    fn reads_what_a_browser_sends() {
        let state = State::read(&[4, 0x11, 200, 17, 0, 0x80, 0xff, 0x7f, 1, 0, 0xff, 0xff]);
        assert_eq!(state, State { buttons: 0x1104, triggers: [200, 17], sticks: [-32768, 32767, 1, -1] });
        assert_eq!(state.report(), [0, 20, 4, 0x11, 200, 17, 0, 0x80, 0xff, 0x7f, 1, 0, 0xff, 0xff, 0, 0, 0, 0, 0, 0]);
    }

    #[tokio::test]
    async fn tells_only_what_is_new() {
        let pad = Gamepad::new("1");
        let poll = || pad.submit(Urb { endpoint: 1, to_host: true, length: 32, ..Urb::default() });
        assert_eq!(poll().await.data, State::default().report());
        pad.set(State::default());
        assert!(timeout(Duration::from_millis(20), poll()).await.is_err());
        let pressed = State { buttons: 1, ..State::default() };
        pad.set(pressed);
        assert_eq!(poll().await.data, pressed.report());
        assert_eq!(pad.submit(control(0x80, 6, 0x0100, 0, 8)).await.data.len(), 8);
        assert_eq!(pad.submit(control(0xc0, 1, 0, 0, 8)).await.status, STALL);
    }
}
