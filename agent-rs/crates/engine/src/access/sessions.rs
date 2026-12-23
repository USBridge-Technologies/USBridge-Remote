//! Guests who are here now, or wait to be let in. A restart ends them all,
//! which is the safe direction.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use usbridge_agent_admin::types::Policy;

use super::Principal;

/// Somebody who walked away has to be let in again.
const IDLE: TimeDelta = TimeDelta::minutes(10);
/// Nobody answered: that is a no.
const UNANSWERED: TimeDelta = TimeDelta::seconds(90);
/// A refused guest's app must not ask again and again.
const REFUSED: TimeDelta = TimeDelta::seconds(30);
/// Without a stream, who asked for nothing this long is gone.
const GONE: TimeDelta = TimeDelta::seconds(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Pending,
    Allowed,
    Denied,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub share_id: String,
    pub label: String,
    pub email: String,
    pub role: String,
    pub policy: Policy,
    pub local: bool,
    pub state: State,
    pub started_at: DateTime<Utc>,
    pub last_active: DateTime<Utc>,
}

impl Session {
    fn over(&self, now: DateTime<Utc>) -> bool {
        match self.state {
            State::Allowed => now - self.last_active > IDLE,
            State::Pending => now - self.started_at > UNANSWERED,
            State::Denied => now - self.last_active > REFUSED,
        }
    }
}

#[derive(Default)]
pub struct Sessions(HashMap<String, Session>);

impl Sessions {
    /// A guest asks to come in, or is here already. The second part is true
    /// for a new session.
    pub fn hello(&mut self, guest: &Principal, now: DateTime<Utc>) -> (State, bool) {
        if let Some(session) = self.0.get_mut(&guest.share_id).filter(|s| !s.over(now)) {
            if session.state != State::Denied {
                session.last_active = now;
            }
            return (session.state, false);
        }
        let state = if guest.require_consent { State::Pending } else { State::Allowed };
        self.0.insert(guest.share_id.clone(), Session {
            share_id: guest.share_id.clone(),
            label: guest.label.clone(),
            email: guest.email.clone(),
            role: guest.role.clone(),
            policy: guest.policy.clone(),
            local: guest.local,
            state,
            started_at: now,
            last_active: now,
        });
        (state, true)
    }

    /// Whether the guest may go on, which also counts as activity.
    pub fn allowed(&mut self, id: &str, now: DateTime<Utc>) -> bool {
        match self.0.get_mut(id) {
            Some(session) if session.state == State::Allowed && !session.over(now) => {
                session.last_active = now;
                true
            }
            _ => false,
        }
    }

    /// The answer to one who waits; false if nobody does.
    pub fn decide(&mut self, id: &str, allow: bool, now: DateTime<Utc>) -> bool {
        let Some(session) = self.0.get_mut(id).filter(|s| s.state == State::Pending && !s.over(now)) else { return false };
        session.state = if allow { State::Allowed } else { State::Denied };
        session.last_active = now;
        true
    }

    pub fn end(&mut self, id: &str) -> bool {
        self.0.remove(id).is_some()
    }

    /// New rights count for who is here already.
    pub fn set_policy(&mut self, id: &str, policy: &Policy) {
        if let Some(session) = self.0.get_mut(id) {
            session.policy = policy.clone();
        }
    }

    pub fn list(&mut self, now: DateTime<Utc>) -> Vec<Session> {
        self.0.retain(|_, session| !session.over(now));
        let mut sessions: Vec<_> = self.0.values().cloned().collect();
        sessions.sort_by(|a, b| (a.started_at, &a.share_id).cmp(&(b.started_at, &b.share_id)));
        sessions
    }

    /// Guests who are connected this moment.
    pub fn here(&mut self, streaming: bool, now: DateTime<Utc>) -> Vec<Session> {
        let mut sessions = self.list(now);
        sessions.retain(|s| s.state == State::Allowed && (streaming || now - s.last_active <= GONE));
        sessions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest(require_consent: bool) -> Principal {
        Principal { share_id: "a".into(), require_consent, ..Default::default() }
    }

    #[test]
    fn consent_is_asked_once_and_lapses() {
        let (mut sessions, now) = (Sessions::default(), Utc::now());
        assert_eq!(sessions.hello(&guest(true), now), (State::Pending, true));
        assert_eq!(sessions.hello(&guest(true), now), (State::Pending, false));
        assert!(!sessions.allowed("a", now));
        assert!(!sessions.decide("a", true, now + TimeDelta::seconds(91)), "too late");
        assert_eq!(sessions.hello(&guest(true), now + TimeDelta::seconds(91)), (State::Pending, true));
        assert!(sessions.decide("a", true, now + TimeDelta::seconds(92)));
        assert!(sessions.allowed("a", now + TimeDelta::seconds(93)));
        assert!(!sessions.allowed("a", now + TimeDelta::minutes(20)), "walked away");
    }

    #[test]
    fn a_no_holds_for_a_while() {
        let (mut sessions, now) = (Sessions::default(), Utc::now());
        sessions.hello(&guest(true), now);
        assert!(sessions.decide("a", false, now) && !sessions.decide("a", true, now));
        assert!(!sessions.allowed("a", now));
        assert_eq!(sessions.hello(&guest(true), now + TimeDelta::seconds(20)), (State::Denied, false));
        assert_eq!(sessions.hello(&guest(true), now + TimeDelta::seconds(31)), (State::Pending, true));
    }

    #[test]
    fn a_stream_keeps_its_guest_here() {
        let (mut sessions, now) = (Sessions::default(), Utc::now());
        assert_eq!(sessions.hello(&guest(false), now), (State::Allowed, true));
        let later = now + TimeDelta::seconds(30);
        assert_eq!((sessions.here(false, later).len(), sessions.here(true, later).len()), (0, 1));
        assert!(sessions.end("a") && !sessions.end("a"));
    }
}
