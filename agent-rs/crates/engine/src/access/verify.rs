//! Checks who sent a request.

use std::collections::HashMap;

use aws_lc_rs::{constant_time::verify_slices_are_equal, signature::{ECDSA_P256_SHA256_FIXED, ED25519, UnparsedPublicKey}};
use base64::{Engine, engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD}};
use serde::Deserialize;
use usbridge_core::crypto;

use super::AccessError;

/// How far a request's clock may be off, in seconds.
const SKEW: i64 = 60;
/// The key of the USBridge backend, which signs guests' tickets.
pub const BACKEND_KEY: &str = "BOr0FAQyGQhmg6CZdgcRDekKrP2A++60WKvhW52tV58=";
const TICKET: &str = "usbgst1";

/// The signed parts of a request.
#[derive(Debug, Clone, Copy)]
pub struct Signed<'a> {
    pub method: &'a str,
    pub uri: &'a str,
    pub time: &'a str,
    pub signature: &'a str,
    pub body: &'a [u8],
}

impl Signed<'_> {
    pub fn is_recent(&self, now: i64) -> bool {
        self.time.parse::<i64>().is_ok_and(|time| now.abs_diff(time) <= SKEW as u64)
    }

    /// Signed with a secret both sides know.
    pub fn by_secret(&self, secret: &str) -> bool {
        let expected = crypto::sign_request(secret.as_bytes(), self.method, self.uri, self.time, self.body);
        !secret.is_empty() && verify_slices_are_equal(expected.as_bytes(), self.signature.as_bytes()).is_ok()
    }

    /// Signed with the P-256 key a guest's app made.
    fn by_key(&self, key: &str) -> bool {
        let (Ok(key), Ok(signature)) = (B64.decode(key), B64.decode(self.signature)) else { return false };
        // The bare point is at the end of an SPKI document.
        const POINT: usize = 65;
        const SPKI: [u8; 26] = [0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00];
        let point = key.strip_prefix(&SPKI).unwrap_or(&key);
        let message = [self.method.as_bytes(), self.uri.as_bytes(), self.time.as_bytes(), self.body].concat();
        point.len() == POINT && UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point).verify(&message, &signature).is_ok()
    }
}

/// What the backend says about a guest who signed in.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Ticket {
    v: u32,
    pub sid: String,
    hw: String,
    pub em: String,
    gpk: String,
    iat: i64,
    exp: i64,
}

pub struct Verifier {
    backend_key: Vec<u8>,
    machine: String,
    /// Signatures seen lately, so that nobody can send a request again.
    seen: HashMap<String, i64>,
}

impl Verifier {
    pub fn new(backend_key: &str, machine: &str) -> Self {
        Self { backend_key: B64.decode(backend_key).unwrap_or_default(), machine: machine.to_owned(), seen: HashMap::new() }
    }

    fn ticket(&self, ticket: &str, now: i64) -> Option<Ticket> {
        let (signed, signature) = ticket.rsplit_once('.')?;
        let claims = signed.strip_prefix(TICKET)?.strip_prefix('.')?;
        let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
        UnparsedPublicKey::new(&ED25519, &self.backend_key).verify(signed.as_bytes(), &signature).ok()?;
        let ticket: Ticket = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).ok()?).ok()?;
        let good = ticket.v == 1 && ticket.exp > now && ticket.iat <= now + SKEW && !self.machine.is_empty() && ticket.hw == self.machine;
        good.then_some(ticket)
    }

    /// A guest's request: the ticket says who, the signature that it is them.
    /// Whether they may come in is for the list of shares to say.
    pub fn guest(&mut self, request: &Signed, ticket: &str, now: i64) -> Result<Ticket, AccessError> {
        let ticket = self.ticket(ticket, now).ok_or(AccessError::Unknown)?;
        if !request.is_recent(now) || !request.by_key(&ticket.gpk) {
            return Err(AccessError::Unknown);
        }
        self.seen.retain(|_, at| now - *at <= 2 * SKEW);
        if self.seen.insert(request.signature.to_owned(), now).is_some() {
            return Err(AccessError::Unknown);
        }
        Ok(ticket)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use aws_lc_rs::{rand::SystemRandom, signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair}};
    use serde_json::json;

    use super::*;

    /// The backend and a guest's app.
    pub struct Cloud {
        backend: Ed25519KeyPair,
        guest: EcdsaKeyPair,
    }

    impl Cloud {
        pub fn new() -> Self {
            Self { backend: Ed25519KeyPair::generate().unwrap(), guest: EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap() }
        }
        pub fn key(&self) -> String {
            B64.encode(self.backend.public_key())
        }
        pub fn ticket(&self, share: &str, email: &str, machine: &str, now: i64) -> String {
            let claims = json!({ "v": 1, "sid": share, "hw": machine, "em": email, "role": "viewer", "gpk": B64.encode(self.guest.public_key()), "iat": now, "exp": now + 600 });
            let signed = format!("{TICKET}.{}", URL_SAFE_NO_PAD.encode(claims.to_string()));
            format!("{signed}.{}", URL_SAFE_NO_PAD.encode(self.backend.sign(signed.as_bytes())))
        }
        pub fn sign(&self, method: &str, uri: &str, time: &str, body: &str) -> String {
            B64.encode(self.guest.sign(&SystemRandom::new(), format!("{method}{uri}{time}{body}").as_bytes()).unwrap())
        }
    }

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn a_guest_is_known_by_ticket_and_signature() {
        let cloud = Cloud::new();
        let mut verifier = Verifier::new(&cloud.key(), "hw");
        let (ticket, time) = (cloud.ticket("s", "a@b.c", "hw", NOW), NOW.to_string());
        let signature = cloud.sign("POST", "/api/mouse", &time, "{}");
        let request = Signed { method: "POST", uri: "/api/mouse", time: &time, signature: &signature, body: b"{}" };
        assert_eq!(verifier.guest(&request, &ticket, NOW).unwrap().em, "a@b.c");
        assert!(verifier.guest(&request, &ticket, NOW).is_err(), "sent again");

        let mut fresh = Verifier::new(&cloud.key(), "hw");
        assert!(fresh.guest(&Signed { body: b"{ }", ..request }, &ticket, NOW).is_err(), "another body");
        assert!(fresh.guest(&request, &ticket, NOW + 61).is_err(), "too old");
        assert!(fresh.guest(&request, &ticket, NOW + 601).is_err(), "the ticket ended");
        assert!(fresh.guest(&request, &cloud.ticket("s", "a@b.c", "other", NOW), NOW).is_err(), "for another computer");
        assert!(Verifier::new(BACKEND_KEY, "hw").guest(&request, &ticket, NOW).is_err(), "signed by somebody else");
        assert!(fresh.guest(&request, "usbgst1.e30.", NOW).is_err() && fresh.guest(&request, "", NOW).is_err());
    }

    #[test]
    fn an_empty_secret_signs_nothing() {
        let time = NOW.to_string();
        let signature = crypto::sign_request(b"", "GET", "/", &time, b"");
        let request = Signed { method: "GET", uri: "/", time: &time, signature: &signature, body: b"" };
        assert!(!request.by_secret(""));
        let signature = crypto::sign_request(b"k", "GET", "/", &time, b"");
        assert!(Signed { signature: &signature, ..request }.by_secret("k"));
        assert!(!Signed { signature: &signature, ..request }.by_secret("l"));
    }
}
