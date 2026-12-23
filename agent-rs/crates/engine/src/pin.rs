//! The administrator PIN, kept as an Argon2id hash:
//! `argon2id$v=19$m=65536,t=3,p=1$<salt>$<hash>`.

use argon2::{Algorithm, Argon2, Params, Version};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as B64};
use rand::RngCore;

const LENGTH: usize = 32;

#[derive(Debug, thiserror::Error)]
#[error("the PIN needs at least 4 characters")]
pub struct TooShort;

fn derive(pin: &str, salt: &[u8], params: Params, length: usize) -> Option<Vec<u8>> {
    let mut hash = vec![0; length];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(pin.as_bytes(), salt, &mut hash).ok()?;
    Some(hash)
}

/// Takes a tenth of a second on purpose: not for the async threads.
pub fn hash(pin: &str) -> Result<String, TooShort> {
    if pin.len() < 4 {
        return Err(TooShort);
    }
    let mut salt = [0; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let params = Params::new(64 << 10, 3, 1, Some(LENGTH)).expect("constant parameters");
    let hash = derive(pin, &salt, params, LENGTH).expect("constant lengths");
    Ok(format!("argon2id$v=19$m=65536,t=3,p=1${}${}", B64.encode(salt), B64.encode(hash)))
}

pub fn matches(stored: &str, pin: &str) -> bool {
    let check = || {
        let mut parts = stored.split('$');
        let (kind, _version, costs, salt, hash) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        if kind != "argon2id" || parts.next().is_some() || pin.is_empty() {
            return None;
        }
        let cost = |name: char| costs.split(',').find_map(|c| c.strip_prefix(name)?.strip_prefix('=')?.parse().ok());
        let (salt, hash) = (B64.decode(salt).ok()?, B64.decode(hash).ok()?);
        let params = Params::new(cost('m')?, cost('t')?, cost('p')?, Some(hash.len())).ok()?;
        verify_slices_are_equal(&derive(pin, &salt, params, hash.len())?, &hash).ok()
    };
    check().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_pin_matches() {
        let stored = hash("2580").unwrap();
        assert!(stored.starts_with("argon2id$v=19$m=65536,t=3,p=1$"));
        assert!(matches(&stored, "2580") && !matches(&stored, "2581") && !matches(&stored, ""));
        assert!(hash("123").is_err());
    }

    #[test]
    fn a_damaged_hash_matches_nothing() {
        for stored in ["", "argon2id", "argon2id$v=19$m=0,t=0,p=0$AAAA$AAAA", "argon2id$v=19$$c2FsdHNhbHQ$", "bcrypt$v=19$m=65536,t=3,p=1$c2FsdHNhbHQ$AAAA"] {
            assert!(!matches(stored, "2580"), "{stored}");
        }
    }
}
