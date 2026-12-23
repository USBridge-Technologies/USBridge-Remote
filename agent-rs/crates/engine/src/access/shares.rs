//! Who was given access, in `guests.json`. This record decides; the cloud
//! only sends the invitations.

use std::{collections::HashMap, fs, io::{self, ErrorKind}, path::{Path, PathBuf}};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use usbridge_agent_admin::types::{Policy, Share};

use super::AccessError;
use crate::files;

/// How exactly "last seen" is known; the file is not written for less.
const SEEN_EVERY: i64 = 60;
/// Devices one person may pair.
const MOST_CERTIFICATES: usize = 4;

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    shares: Vec<Share>,
}

pub struct Shares {
    path: PathBuf,
    by_id: HashMap<String, Share>,
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    rand::thread_rng().fill_bytes(&mut bytes);
    bytes
}

fn new_id() -> String {
    URL_SAFE_NO_PAD.encode(random::<16>())
}

fn check_name(name: &str) -> Result<&str, AccessError> {
    let name = name.trim();
    if name.is_empty() || name.len() > 120 { Err(AccessError::BadShare("a name of up to 120 letters is needed")) } else { Ok(name) }
}

impl Shares {
    pub fn open(state_dir: &Path) -> io::Result<Self> {
        let path = state_dir.join("guests.json");
        let file: File = match fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text)?,
            Err(error) if error.kind() == ErrorKind::NotFound => File::default(),
            Err(error) => return Err(error),
        };
        Ok(Self { path, by_id: file.shares.into_iter().filter(|s| !s.id.is_empty()).map(|s| (s.id.clone(), s)).collect() })
    }

    fn save(&self) -> io::Result<()> {
        let mut shares: Vec<_> = self.by_id.values().cloned().collect();
        shares.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        files::replace(&self.path, &serde_json::to_vec_pretty(&File { shares })?)
    }

    /// Changes one share, on disk too; if that fails nothing has changed.
    fn change(&mut self, id: &str, change: impl FnOnce(&mut Share)) -> Result<Share, AccessError> {
        let share = self.by_id.get_mut(id).ok_or(AccessError::NoShare)?;
        let old = share.clone();
        change(share);
        let new = share.clone();
        if new != old
            && let Err(error) = self.save()
        {
            self.by_id.insert(id.to_owned(), old);
            return Err(error.into());
        }
        Ok(new)
    }

    /// Access with a token that is made here and works without any cloud.
    pub fn create(&mut self, name: &str, policy: Policy, expires_at: i64, require_consent: bool, now: i64) -> Result<Share, AccessError> {
        if expires_at != 0 && expires_at <= now {
            return Err(AccessError::BadShare("the end is in the past"));
        }
        self.add(Share {
            id: new_id(),
            label: check_name(name)?.to_owned(),
            role: "custom".into(),
            policy: Some(policy),
            local: true,
            local_secret: hex::encode(random::<32>()),
            require_consent,
            expires_at,
            created_at: now,
            ..Default::default()
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn invite(&mut self, email: &str, role: &str, policy: Option<Policy>, expires_at: i64, require_consent: bool, network: &str, now: i64) -> Result<Share, AccessError> {
        let email = email.trim().to_lowercase();
        if !email.contains('@') || email.len() > 254 {
            return Err(AccessError::BadShare("that is no e-mail address"));
        }
        let role = if policy.is_some() { "custom" } else { role };
        if policy.is_none() && !matches!(role, "viewer" | "operator" | "technician") {
            return Err(AccessError::BadShare("there is no such role"));
        }
        self.add(Share { id: new_id(), email, role: role.into(), policy, require_consent, expires_at, created_at: now, network: network.into(), ..Default::default() })
    }

    fn add(&mut self, share: Share) -> Result<Share, AccessError> {
        self.by_id.insert(share.id.clone(), share.clone());
        if let Err(error) = self.save() {
            self.by_id.remove(&share.id);
            return Err(error.into());
        }
        Ok(share)
    }

    pub fn update(&mut self, id: &str, name: &str, policy: Policy, require_consent: bool, expires_at: i64) -> Result<Share, AccessError> {
        let name = if name.trim().is_empty() { None } else { Some(check_name(name)?.to_owned()) };
        self.change(id, |share| {
            if let Some(name) = name {
                share.label = name;
            }
            share.policy = Some(policy);
            share.role = "custom".into();
            share.require_consent = require_consent;
            share.expires_at = expires_at;
        })
    }

    pub fn revoke(&mut self, id: &str, now: i64) -> Result<Share, AccessError> {
        self.change(id, |share| {
            if share.revoked_at == 0 {
                share.revoked_at = now;
            }
        })
    }

    pub fn remove(&mut self, id: &str) -> Result<(), AccessError> {
        self.by_id.remove(id).ok_or(AccessError::NoShare)?;
        Ok(self.save()?)
    }

    pub fn touch(&mut self, id: &str, now: i64) {
        let due = self.by_id.get(id).is_some_and(|s| now - s.last_seen_at >= SEEN_EVERY);
        if due && let Err(error) = self.change(id, |share| share.last_seen_at = now) {
            tracing::warn!(target: "access", %error, "the last visit was not noted");
        }
    }

    pub fn add_certificate(&mut self, id: &str, fingerprint: &str) -> Result<(), AccessError> {
        let share = self.get(id).ok_or(AccessError::NoShare)?;
        if share.fingerprints.iter().any(|f| f == fingerprint) {
            return Ok(());
        }
        if share.fingerprints.len() >= MOST_CERTIFICATES {
            return Err(AccessError::BadShare("too many devices are paired already"));
        }
        self.change(id, |share| share.fingerprints.push(fingerprint.to_owned())).map(drop)
    }

    pub fn forget_certificate(&mut self, id: &str, fingerprint: &str) -> Result<(), AccessError> {
        self.change(id, |share| share.fingerprints.retain(|f| f != fingerprint)).map(drop)
    }

    pub fn get(&self, id: &str) -> Option<&Share> {
        self.by_id.get(id)
    }

    /// The newest first, those that ended included.
    pub fn list(&self) -> Vec<Share> {
        let mut shares: Vec<_> = self.by_id.values().cloned().collect();
        shares.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        shares
    }

    pub fn live(&self, now: i64) -> usize {
        self.by_id.values().filter(|s| s.live(now)).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_survive_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let mut shares = Shares::open(folder.path()).unwrap();
        let share = shares.create(" Anna ", Policy::operator(), 0, true, 100).unwrap();
        assert_eq!((share.label.as_str(), share.local_secret.len()), ("Anna", 64));
        shares.add_certificate(&share.id, "aa").unwrap();
        shares.revoke(&share.id, 200).unwrap();
        shares.revoke(&share.id, 300).unwrap();
        let again = Shares::open(folder.path()).unwrap();
        let share = again.get(&share.id).unwrap();
        assert_eq!((share.revoked_at, share.fingerprints.len(), share.rights()), (200, 1, Policy::operator()));
        assert_eq!(again.live(1000), 0);
    }

    /// As the Go agent writes it.
    #[test]
    fn reads_a_go_file() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("guests.json"), r#"{"shares":[{"id":"x","email":"a@b.c","role":"operator","require_consent":true,"created_at":5,"network":"usbridge"},{"id":"y","label":"L","role":"custom","policy":{"caps":3,"usb":{"allow_hid":false,"allow_pen_tablet":false,"allow_audio":false,"allow_mass_storage":false,"allow_other":false}},"local":true,"local_secret":"ff","require_consent":false,"created_at":9}]}"#).unwrap();
        let mut shares = Shares::open(folder.path()).unwrap();
        assert_eq!(shares.list().iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["y", "x"]);
        assert_eq!(shares.get("x").unwrap().rights(), Policy::operator());
        shares.touch("x", 1000);
        assert_eq!(Shares::open(folder.path()).unwrap().get("x").unwrap().network, "usbridge");
    }

    #[test]
    fn nonsense_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let mut shares = Shares::open(folder.path()).unwrap();
        assert!(shares.create(" ", Policy::viewer(), 0, false, 1).is_err());
        assert!(shares.create("a", Policy::viewer(), 5, false, 10).is_err());
        assert!(matches!(shares.update("no", "a", Policy::viewer(), false, 0), Err(AccessError::NoShare)));
        fs::write(folder.path().join("guests.json"), "{").unwrap();
        assert!(Shares::open(folder.path()).is_err(), "a damaged list is not an empty one");
    }
}
