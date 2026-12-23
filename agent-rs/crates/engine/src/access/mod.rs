//! Access for others than the owner: each has a token or an invitation of
//! their own, with rights and an end, and never learns the main token.

mod audit;
mod sessions;
mod shares;
pub mod verify;

use std::{io, path::{Path, PathBuf}, sync::Mutex};

use chrono::Utc;
use serde::Serialize;
use usbridge_agent_admin::types::{Budget, Caps, Policy, Share, UsbPolicy};

pub use audit::Event;
pub use sessions::{Session, State};
use verify::{Signed, Verifier};

use crate::{engine::lock, files};

/// How many people a free plan lets in at a time.
const FREE_SHARES: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum AccessError {
    #[error("{0}")]
    BadShare(&'static str),
    #[error("there is no such access")]
    NoShare,
    #[error("the free plan lets in one more person: end the other access first, or get Pro")]
    Full,
    #[error("the credentials are not valid")]
    Unknown,
    #[error("the access has ended")]
    Ended,
    #[error("this cannot be saved: {0}")]
    File(#[from] io::Error),
}

/// Who a request is from, if not from the owner.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Principal {
    pub share_id: String,
    pub label: String,
    pub email: String,
    pub role: String,
    pub policy: Policy,
    pub local: bool,
    pub require_consent: bool,
}

impl From<&Share> for Principal {
    fn from(share: &Share) -> Self {
        Self {
            share_id: share.id.clone(),
            label: share.label.clone(),
            email: share.email.clone(),
            role: share.role.clone(),
            policy: share.rights(),
            local: share.local,
            require_consent: share.require_consent,
        }
    }
}

/// Tells the USB broker what guests may plug in.
#[derive(Serialize, Default)]
struct UsbRules {
    restricted: bool,
    policy: UsbPolicy,
}

type Ended = Box<dyn Fn(&str) + Send + Sync>;

pub struct Access {
    state_dir: PathBuf,
    shares: Mutex<shares::Shares>,
    sessions: Mutex<sessions::Sessions>,
    verifier: Mutex<Verifier>,
    audit: audit::Audit,
    /// Cuts a stream that is still running.
    ended: Ended,
}

fn now() -> i64 {
    Utc::now().timestamp()
}

impl Access {
    pub fn open(state_dir: &Path, verifier: Verifier, ended: impl Fn(&str) + Send + Sync + 'static) -> io::Result<Self> {
        let access = Self {
            state_dir: state_dir.to_owned(),
            shares: Mutex::new(shares::Shares::open(state_dir)?),
            sessions: Mutex::default(),
            verifier: Mutex::new(verifier),
            audit: audit::Audit::new(state_dir),
            ended: Box::new(ended),
        };
        access.write_usb_rules();
        Ok(access)
    }

    pub fn note(&self, event: &str, id: &str, detail: &str) {
        let share = lock(&self.shares).get(id).cloned();
        self.audit.write(event, share.as_ref(), detail, Utc::now());
    }

    pub fn list(&self) -> Vec<Share> {
        lock(&self.shares).list()
    }

    pub fn get(&self, id: &str) -> Option<Share> {
        lock(&self.shares).get(id).cloned()
    }

    pub fn budget(&self, paid: bool) -> Budget {
        Budget { used: lock(&self.shares).live(now()) as u32, limit: if paid { 0 } else { FREE_SHARES }, paid }
    }

    fn has_room(&self, paid: bool) -> Result<(), AccessError> {
        let budget = self.budget(paid);
        if budget.limit > 0 && budget.used >= budget.limit { Err(AccessError::Full) } else { Ok(()) }
    }

    pub fn create(&self, name: &str, policy: Policy, lasts: i64, require_consent: bool, paid: bool) -> Result<Share, AccessError> {
        self.has_room(paid)?;
        let now = now();
        let expires_at = if lasts > 0 { now.saturating_add(lasts) } else { 0 };
        let share = lock(&self.shares).create(name, policy, expires_at, require_consent, now)?;
        self.note("local_created", &share.id, &share.label);
        Ok(share)
    }

    /// Somebody the server is to invite.
    #[allow(clippy::too_many_arguments)]
    pub fn invite(&self, email: &str, role: &str, policy: Option<Policy>, lasts: i64, require_consent: bool, network: &str, paid: bool) -> Result<Share, AccessError> {
        self.has_room(paid)?;
        let now = now();
        let expires_at = if lasts > 0 { now.saturating_add(lasts) } else { 0 };
        lock(&self.shares).invite(email, role, policy, expires_at, require_consent, network, now)
    }

    /// As if it had never been.
    pub fn forget(&self, id: &str) -> Result<(), AccessError> {
        lock(&self.shares).remove(id)
    }

    /// What the server has not been told of who came.
    pub fn unsent(&self) -> Vec<Event> {
        self.audit.unsent()
    }

    pub fn not_sent(&self, events: Vec<Event>) {
        self.audit.not_sent(events);
    }

    pub fn update(&self, id: &str, name: &str, policy: Policy, require_consent: bool, expires_at: i64, paid: bool) -> Result<Share, AccessError> {
        let old = self.get(id).ok_or(AccessError::NoShare)?;
        // Letting in again somebody whose time was over takes a place, too.
        if old.revoked_at == 0 && old.expired(now()) && (expires_at == 0 || expires_at > now()) {
            self.has_room(paid)?;
        }
        let share = lock(&self.shares).update(id, name, policy, require_consent, expires_at)?;
        lock(&self.sessions).set_policy(id, &share.rights());
        self.note("policy_updated", id, share.name());
        self.write_usb_rules();
        Ok(share)
    }

    pub fn revoke(&self, id: &str) -> Result<(), AccessError> {
        lock(&self.shares).revoke(id, now())?;
        self.note("revoked", id, "");
        self.cut(id);
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<(), AccessError> {
        self.cut(id);
        self.note("deleted", id, "");
        lock(&self.shares).remove(id)
    }

    /// Sends a guest away. Their access stays, unless it was taken before.
    pub fn end(&self, id: &str, why: &str) {
        if self.cut(id) {
            self.note(why, id, "");
        }
    }

    fn cut(&self, id: &str) -> bool {
        let was_here = lock(&self.sessions).end(id);
        if was_here {
            self.write_usb_rules();
        }
        // A stream can outlive its session.
        (self.ended)(id);
        was_here
    }

    pub fn hello(&self, guest: &Principal) -> State {
        let (state, new) = lock(&self.sessions).hello(guest, Utc::now());
        if new {
            tracing::info!(target: "access", share = guest.share_id, ?state, "a guest came");
            self.note(if state == State::Allowed { "allowed" } else { "requested" }, &guest.share_id, "");
            self.write_usb_rules();
        }
        lock(&self.shares).touch(&guest.share_id, now());
        state
    }

    pub fn allowed(&self, guest: &Principal) -> bool {
        let allowed = lock(&self.sessions).allowed(&guest.share_id, Utc::now());
        if allowed {
            lock(&self.shares).touch(&guest.share_id, now());
        }
        allowed
    }

    /// By the rights they have now, not those they came with.
    pub fn still_may(&self, guest: &Principal, caps: Caps) -> bool {
        self.get(&guest.share_id).is_some_and(|share| share.live(now()) && Principal::from(&share).policy.caps.contains(caps)) && self.allowed(guest)
    }

    /// For what comes without a name: every guest who is here may do it.
    pub fn everybody_may(&self, caps: Caps) -> bool {
        self.here(false).iter().all(|s| self.get(&s.share_id).is_some_and(|share| share.rights().caps.contains(caps)))
    }

    /// The answer to a guest who waits; false if nobody does.
    pub fn decide(&self, id: &str, allow: bool) -> bool {
        let decided = lock(&self.sessions).decide(id, allow, Utc::now());
        if decided {
            self.note(if allow { "allowed" } else { "denied" }, id, "host");
            self.write_usb_rules();
            if !allow {
                (self.ended)(id);
            }
        }
        decided
    }

    pub fn sessions(&self) -> Vec<Session> {
        lock(&self.sessions).list(Utc::now())
    }

    pub fn waiting(&self) -> Vec<Session> {
        self.sessions().into_iter().filter(|s| s.state == State::Pending).collect()
    }

    pub fn here(&self, streaming: bool) -> Vec<Session> {
        lock(&self.sessions).here(streaming, Utc::now())
    }

    /// Whom a share lets in, unless it ended.
    fn principal(&self, id: &str, fits: impl FnOnce(&Share) -> bool) -> Result<Principal, AccessError> {
        let shares = lock(&self.shares);
        let share = shares.get(id).filter(|s| fits(s)).ok_or(AccessError::Unknown)?;
        if share.live(now()) { Ok(share.into()) } else { Err(AccessError::Ended) }
    }

    /// Somebody invited by e-mail.
    pub fn verify_guest(&self, request: &Signed, ticket: &str) -> Result<Principal, AccessError> {
        let ticket = lock(&self.verifier).guest(request, ticket, now())?;
        self.principal(&ticket.sid, |share| !share.local && share.email.eq_ignore_ascii_case(&ticket.em))
    }

    /// Somebody with a token made here.
    pub fn verify_token(&self, request: &Signed, id: &str) -> Result<Principal, AccessError> {
        if !request.is_recent(now()) {
            return Err(AccessError::Unknown);
        }
        self.principal(id.trim(), |share| share.local && request.by_secret(&share.local_secret))
    }

    pub fn bind_certificate(&self, id: &str, fingerprint: &str) -> Result<(), AccessError> {
        lock(&self.shares).add_certificate(id, fingerprint)
    }

    pub fn forget_certificate(&self, id: &str, fingerprint: &str) -> Result<(), AccessError> {
        lock(&self.shares).forget_certificate(id, fingerprint)
    }

    /// Ends sessions whose access is over. Gives back the certificates such
    /// guests have left with the streamer.
    pub fn sweep(&self) -> Vec<(String, String)> {
        let now = now();
        let live = |id: &str| lock(&self.shares).get(id).is_some_and(|s| s.live(now));
        for session in self.sessions() {
            if !live(&session.share_id) {
                self.end(&session.share_id, "expired");
            }
        }
        let over = self.list().into_iter().filter(|s| !s.live(now));
        over.flat_map(|s| s.fingerprints.into_iter().map(move |f| (s.id.clone(), f))).collect()
    }

    /// What every guest here may plug in: with several, only what all may.
    fn write_usb_rules(&self) {
        let guests: Vec<_> = self.sessions().into_iter().filter(|s| s.state == State::Allowed).map(|s| s.policy.usb).collect();
        let rules = UsbRules { restricted: !guests.is_empty(), policy: guests.into_iter().reduce(common).unwrap_or_default() };
        let text = serde_json::to_vec_pretty(&rules).expect("plain data");
        if let Err(error) = files::replace(&self.state_dir.join("usb_policy.json"), &text) {
            tracing::error!(target: "access", %error, "the rules for USB devices cannot be written");
        }
    }
}

fn common(a: UsbPolicy, b: UsbPolicy) -> UsbPolicy {
    let id = |text: &String| text.trim().to_lowercase();
    let theirs: Vec<_> = b.allowed_vid_pids.iter().map(id).collect();
    UsbPolicy {
        allow_hid: a.allow_hid && b.allow_hid,
        allow_pen_tablet: a.allow_pen_tablet && b.allow_pen_tablet,
        allow_audio: a.allow_audio && b.allow_audio,
        allow_mass_storage: a.allow_mass_storage && b.allow_mass_storage,
        allow_other: a.allow_other && b.allow_other,
        allowed_vid_pids: a.allowed_vid_pids.into_iter().filter(|d| theirs.contains(&id(d))).collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, atomic::{AtomicUsize, Ordering}};

    use super::*;

    fn access(folder: &Path) -> (Access, Arc<AtomicUsize>) {
        let ended = Arc::new(AtomicUsize::new(0));
        let count = ended.clone();
        let access = Access::open(folder, Verifier::new("", ""), move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        (access.unwrap(), ended)
    }

    fn rules(folder: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(folder.join("usb_policy.json")).unwrap()).unwrap()
    }

    #[test]
    fn revoking_ends_the_session_and_its_stream() {
        let folder = tempfile::tempdir().unwrap();
        let (access, ended) = access(folder.path());
        let share = access.create("Anna", Policy::technician(), 0, false, false).unwrap();
        assert!(matches!(access.create("Ben", Policy::viewer(), 0, false, false), Err(AccessError::Full)));
        assert_eq!(rules(folder.path())["restricted"], false);
        let guest = Principal::from(&share);
        assert_eq!(access.hello(&guest), State::Allowed);
        assert_eq!(rules(folder.path())["policy"]["allow_mass_storage"], true);
        access.revoke(&share.id).unwrap();
        assert!(!access.allowed(&guest) && access.sessions().is_empty());
        assert_eq!(ended.load(Ordering::Relaxed), 1);
        assert_eq!(rules(folder.path())["restricted"], false);
        let log = std::fs::read_to_string(folder.path().join("audit.log")).unwrap();
        assert!(["local_created", "allowed", "revoked"].iter().all(|e| log.contains(e)) && !log.contains(&share.local_secret));
    }

    #[test]
    fn fewer_rights_count_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let (access, _) = access(folder.path());
        let share = access.create("Anna", Policy::technician(), 0, false, true).unwrap();
        access.hello(&(&share).into());
        access.update(&share.id, "", Policy::viewer(), false, 0, true).unwrap();
        assert_eq!(access.sessions()[0].policy, Policy::viewer());
        assert_eq!(rules(folder.path())["policy"]["allow_mass_storage"], false);
    }

    #[test]
    fn several_guests_may_plug_in_only_what_all_may() {
        let usb = |hid, ids: &[&str]| UsbPolicy { allow_hid: hid, allowed_vid_pids: ids.iter().map(|i| (*i).into()).collect(), ..Default::default() };
        assert_eq!(common(usb(true, &["1234:ABCD", "1:2"]), usb(true, &["1234:abcd"])), usb(true, &["1234:ABCD"]));
        assert_eq!(common(usb(true, &[]), usb(false, &["1:2"])), usb(false, &[]));
    }
}
