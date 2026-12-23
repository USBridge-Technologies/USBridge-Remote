//! Request signing and payload encryption shared with the agent and the
//! account backend.

use aes_gcm::{
    Aes256Gcm, Key, KeyInit, Nonce,
    aead::{Aead, AeadCore, OsRng},
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

pub type Key256 = [u8; 32];

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("malformed base64: {0}")]
    Encoding(#[from] base64::DecodeError),
    #[error("nonce must be 12 bytes")]
    Nonce,
    #[error("decryption failed: wrong key, or the data was changed")]
    Authentication,
}

/// AES-GCM output in the base64 pair every USBridge endpoint uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub ciphertext: String,
    pub nonce: String,
}

pub fn seal(key: &Key256, plaintext: &[u8]) -> Sealed {
    let cipher = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key));
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ciphertext = cipher
        .encrypt(&nonce, plaintext)
        .expect("AES-GCM only fails for inputs over 64 GiB");
    Sealed { ciphertext: B64.encode(ciphertext), nonce: B64.encode(nonce) }
}

pub fn open(key: &Key256, sealed: &Sealed) -> Result<Vec<u8>, CryptoError> {
    let ciphertext = B64.decode(&sealed.ciphertext)?;
    let nonce = B64.decode(&sealed.nonce)?;
    if nonce.len() != 12 {
        return Err(CryptoError::Nonce);
    }
    Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key))
        .decrypt(Nonce::from_slice(&nonce), ciphertext.as_ref())
        .map_err(|_| CryptoError::Authentication)
}

/// The agent never uses the raw secret as a key, only its SHA-256.
pub fn derive_agent_key(secret: &[u8]) -> Key256 {
    Sha256::digest(secret).into()
}

/// `hex(HMAC-SHA256(SHA256(secret), METHOD + URI + TIMESTAMP + BODY))`.
pub fn sign_request(secret: &[u8], method: &str, uri: &str, timestamp: &str, body: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&derive_agent_key(secret)).expect("HMAC takes any key length");
    for part in [method.as_bytes(), uri.as_bytes(), timestamp.as_bytes(), body] {
        mac.update(part);
    }
    hex::encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_round_trips_with_fresh_nonces() {
        let key = derive_agent_key(b"secret");
        let (a, b) = (seal(&key, b"hello"), seal(&key, b"hello"));
        assert_ne!(a.nonce, b.nonce);
        assert_eq!(open(&key, &a).unwrap(), b"hello");
    }

    #[test]
    fn wrong_key_is_an_authentication_error() {
        let sealed = seal(&derive_agent_key(b"a"), b"x");
        assert!(matches!(open(&derive_agent_key(b"b"), &sealed), Err(CryptoError::Authentication)));
    }

    #[test]
    fn bad_nonce_does_not_panic() {
        let sealed = Sealed { ciphertext: String::new(), nonce: B64.encode([0u8; 3]) };
        assert!(matches!(open(&[0; 32], &sealed), Err(CryptoError::Nonce)));
    }

    /// Vector computed independently with Python's hmac module.
    #[test]
    fn signature_matches_reference_vector() {
        assert_eq!(
            sign_request(b"test-secret", "POST", "/api/mouse", "1717760000", br#"{"a":1}"#),
            include_str!("../tests/vectors/hmac.txt").trim()
        );
    }
}
