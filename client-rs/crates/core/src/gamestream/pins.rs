use std::{collections::BTreeMap, sync::{Arc, Mutex, PoisonError}};

use sha2::{Digest, Sha256};

use crate::{api::AgentClient, storage::Storage};

const FILE: &str = "streamers.json";

/// The certificate of each streamer this client has paired with. Streamers
/// sign their own, so only the PIN proves one, and from then on only that one
/// is this machine: the key of the stream goes there.
pub struct Pins {
    storage: Option<Storage>,
    /// By machine: the SHA-256 of its certificate.
    known: Mutex<BTreeMap<String, String>>,
}

impl Pins {
    pub fn load(storage: Storage) -> Arc<Self> {
        let known = Mutex::new(storage.load(FILE));
        Arc::new(Self { storage: Some(storage), known })
    }

    /// Forgotten with this value.
    pub fn in_memory() -> Arc<Self> {
        Arc::new(Self { storage: None, known: Mutex::default() })
    }

    fn get(&self, machine: &str) -> Option<[u8; 32]> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        hex::decode(known.get(machine)?).ok()?.try_into().ok()
    }

    fn set(&self, machine: &str, certificate: [u8; 32]) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(machine.to_owned(), hex::encode(certificate));
        if let Some(Err(error)) = self.storage.as_ref().map(|s| s.save(FILE, &*known)) {
            tracing::error!(target: "video", %error, "the streamer's certificate is not kept: it pairs again next time");
        }
    }
}

/// Which machine a streamer has to be.
#[derive(Clone)]
pub struct Machine {
    pins: Arc<Pins>,
    name: String,
}

impl Machine {
    /// A machine with an agent is known by its key, wherever it is: it has
    /// several addresses, and another one may get one of them.
    pub fn new(pins: Arc<Pins>, agent: Option<&AgentClient>, host: &str) -> Self {
        let name = match agent.map(AgentClient::secret).filter(|s| !s.is_empty()) {
            Some(secret) => {
                let hash = Sha256::new().chain_update("usbridge streamer\0").chain_update(secret).finalize();
                format!("key:{}", hex::encode(&hash[..16]))
            }
            None => format!("host:{}", host.to_lowercase()),
        };
        Self { pins, name }
    }

    pub(super) fn certificate(&self) -> Option<[u8; 32]> {
        self.pins.get(&self.name)
    }

    pub(super) fn has(&self, certificate: [u8; 32]) {
        self.pins.set(&self.name, certificate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_by_machine_not_by_address() {
        crate::init_tls();
        let folder = tempfile::tempdir().unwrap();
        let pins = || Pins::load(Storage::open(folder.path()).unwrap());
        let agent = |key| AgentClient::new("10.0.0.1", key);
        Machine::new(pins(), Some(&agent("key")), "10.0.0.1").has([7; 32]);
        assert_eq!(Machine::new(pins(), Some(&agent("key")), "100.64.0.1").certificate(), Some([7; 32]));
        assert_eq!(Machine::new(pins(), Some(&agent("other")), "10.0.0.1").certificate(), None);
        assert_eq!(Machine::new(pins(), None, "10.0.0.1").certificate(), None);
        let text = std::fs::read_to_string(folder.path().join(FILE)).unwrap();
        assert!(!text.contains("\"key\""), "{text}");
    }
}
