//! End-to-end encrypted sync of saved connections across an account's devices.
//!
//! The backend only stores ciphertext. The key comes from a passphrase it
//! never sees, separate from the account login.

pub mod book;
pub mod cloud;
pub mod engine;
pub mod merge;

use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};

pub use book::ConnectionBook;
pub use engine::{SyncEngine, SyncError};

use crate::crypto::Key256;

/// Same email and passphrase give the same key on every device. Argon2id,
/// t=3, m=64 MiB, p=4; takes ~100 ms, so call it off the UI thread.
pub fn derive_key(email: &str, passphrase: &str) -> Key256 {
    let salt = Sha256::digest(format!("{}:usbridge-sync-connections-v1", email.trim().to_lowercase()));
    let params = Params::new(64 * 1024, 3, 4, Some(32)).expect("constant parameters are valid");
    let mut key = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
        .expect("constant output length is valid");
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Produced by the Go client's `syncconn.DeriveKey`.
    #[test]
    fn key_matches_the_go_client() {
        let expected = include_str!("../../tests/vectors/sync_key.txt").trim();
        assert_eq!(hex::encode(derive_key(" User@Example.com ", "correct horse")), expected);
    }
}
