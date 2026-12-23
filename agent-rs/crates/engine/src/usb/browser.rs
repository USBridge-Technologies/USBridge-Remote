//! Gamepads and tablets of a browser. A browser cannot be connected to, so
//! the device is made up here, for the broker on this same computer, and the
//! browser only sends what it does.

use std::{collections::HashMap, io, net::{Ipv4Addr, SocketAddr}, sync::{Arc, Mutex}, time::{Duration, Instant}};

use rand::RngCore;
use usbridge_usbip::{Export, gamepad::{Gamepad, State}, tunnel::{Keys, new_key}, wacom::Tablet};

use crate::engine::lock;

/// The broker knows devices of browsers by just this address.
const HERE: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);
/// For the browser to start using it.
const VALID: Duration = Duration::from_secs(60);
const MOST: usize = 16;

pub enum Kind {
    Gamepad,
    Tablet(Tablet),
}

enum Hands {
    Gamepad(Gamepad),
    Tablet(Tablet),
}

/// Unplugged when it is dropped.
pub struct Device {
    hands: Hands,
    _export: Export,
}

impl Device {
    pub fn tell(&self, message: &[u8]) {
        match &self.hands {
            Hands::Gamepad(pad) => {
                if let Ok(message) = message.try_into() {
                    pad.set(State::read(message));
                }
            }
            Hands::Tablet(tablet) => {
                tablet.tell(message);
            }
        }
    }
}

/// How the broker gets to it.
#[derive(Debug)]
pub struct Ticket {
    pub id: String,
    pub address: SocketAddr,
    pub number: [u8; 32],
}

/// Those that wait for their browser.
#[derive(Default)]
pub struct Devices(Mutex<HashMap<String, (Instant, Device)>>);

impl Devices {
    pub async fn make(&self, kind: Kind, secret: &str) -> io::Result<Ticket> {
        let serial = hex::encode(rand::thread_rng().next_u64().to_be_bytes());
        let (id, hands) = match kind {
            Kind::Gamepad => (format!("browser-{serial}"), Hands::Gamepad(Gamepad::new(&serial))),
            Kind::Tablet(tablet) => (format!("browser-pen-{serial}"), Hands::Tablet(tablet)),
        };
        let device = match &hands {
            Hands::Gamepad(pad) => pad.device(&id),
            Hands::Tablet(tablet) => tablet.device(&id),
        };
        let (key, number) = new_key(secret.as_bytes(), &id);
        let keys = Arc::new(Keys::default());
        keys.add(key);
        let export = Export::open((HERE, 0).into(), vec![device], keys).await?;
        let address = export.address();
        let mut waiting = lock(&self.0);
        waiting.retain(|_, (since, _)| since.elapsed() < VALID);
        if waiting.len() >= MOST {
            return Err(io::Error::other("too many devices wait already"));
        }
        waiting.insert(id.clone(), (Instant::now(), Device { hands, _export: export }));
        Ok(Ticket { id, address, number })
    }

    /// For the browser it was made for.
    pub fn take(&self, id: &str) -> Option<Device> {
        lock(&self.0).remove(id).map(|(_, device)| device)
    }
}
