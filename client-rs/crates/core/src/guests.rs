//! What an invited guest may do, as the owner ticks it.

use crate::api::types::{Guest, GuestList, GuestPolicy, GuestUsb};

/// Each right on its own. In order: screen, audio, mouse and keyboard, pen,
/// gamepads; clipboard to the host, from it, files; USB input, pens, audio,
/// storage, the rest; virtual displays, making one the main, the others off.
pub type Rights = [bool; 16];

const fn rights(all: &[usize]) -> Rights {
    let (mut rights, mut i) = ([false; 16], 0);
    while i < all.len() {
        rights[all[i]] = true;
        i += 1;
    }
    rights
}

/// Viewer, operator, technician, VFX / TPN: the same sets as in the agent. The
/// film studios' rules (TPN) let nothing be carried in or out.
pub const PRESETS: [Rights; 4] = [rights(&[0, 1]), rights(&[0, 1, 2, 5, 6, 8]), [true; 16], rights(&[0, 1, 2, 3, 8, 9, 13])];
pub const OPERATOR: usize = 1;

/// The agent's bits for each right (`agent/internal/guestauth/caps.go`). The
/// picture's settings come with the screen; storage needs the disks and USB.
const CAPS: [u32; 16] = [1 | 1 << 11, 1 << 1, 1 << 2, 1 << 3, 1 << 4, 1 << 5, 1 << 6, 1 << 7, USB, USB, USB, USB | 1 << 9, USB, 1 << 10, 1 << 12, 1 << 13];
const USB: u32 = 1 << 8;

pub fn policy(rights: &Rights) -> GuestPolicy {
    let caps = rights.iter().zip(CAPS).filter(|(on, _)| **on).fold(0, |all, (_, bits)| all | bits);
    GuestPolicy { caps, usb: GuestUsb { allow_hid: rights[8], allow_pen_tablet: rights[9], allow_audio: rights[10], allow_mass_storage: rights[11], allow_other: rights[12] } }
}

impl Guest {
    /// The e-mail address, or the name of a token made in the agent.
    pub fn name(&self) -> &str {
        [&self.email, &self.label, &self.id].into_iter().find(|n| !n.is_empty()).map_or("", |n| n)
    }

    /// Asks to be let in right now.
    pub fn waits(&self) -> bool {
        self.session == "pending"
    }

    pub fn connected(&self) -> bool {
        self.session == "allowed"
    }

    /// How it stands with this guest, and how long it lasts.
    pub fn status(&self, now: i64) -> String {
        let status = match () {
            () if self.waits() => "Wants to connect",
            () if self.connected() => "Connected",
            () if self.local => "Access token",
            () if self.status == "invited" => "Invited",
            () => "Has access",
        };
        let left = (self.expires_at - now).max(0);
        let (count, unit) = match left {
            _ if self.expires_at == 0 => return status.into(),
            ..3600 => (left / 60, "min"),
            3600..86_400 => (left / 3600, "h"),
            _ => (left / 86_400, if left < 2 * 86_400 { "day" } else { "days" }),
        };
        format!("{status} · {count} {unit} left")
    }
}

impl GuestList {
    /// How many the plan allows; `None` is any number.
    pub fn limit(&self) -> Option<u32> {
        (!self.paid).then_some(self.free_limit.max(1))
    }

    pub fn full(&self) -> bool {
        self.limit().is_some_and(|limit| self.live >= limit)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::api::types::GuestInvite;

    #[test]
    fn rights_become_what_the_agent_knows() {
        let caps = |preset: usize| policy(&PRESETS[preset]).caps;
        // As the agent's own presets, with the picture's settings.
        assert_eq!((caps(0), caps(1), caps(2), caps(3)), (0x803, 0x967, 0x3fff, 0xd0f));
        assert_eq!(policy(&PRESETS[1]).usb, GuestUsb { allow_hid: true, ..Default::default() });
        let mut storage = [false; 16];
        storage[11] = true;
        assert_eq!(policy(&storage), GuestPolicy { caps: 0x300, usb: GuestUsb { allow_mass_storage: true, ..Default::default() } });
    }

    #[test]
    fn an_invitation_reads_as_the_agent_expects() {
        let invitation = GuestInvite { email: "a@b.c".into(), policy: policy(&PRESETS[0]), expires_in: 3600, require_consent: true };
        let usb = json!({"allow_hid": false, "allow_pen_tablet": false, "allow_audio": false, "allow_mass_storage": false, "allow_other": false});
        assert_eq!(serde_json::to_value(invitation).unwrap(), json!({"email": "a@b.c", "policy": {"caps": 0x803, "usb": usb}, "expires_in": 3600, "require_consent": true}));
    }

    #[test]
    fn a_guest_says_how_it_stands() {
        let mut guest = Guest { email: "a@b.c".into(), status: "invited".into(), expires_at: 1000 + 86_400, ..Default::default() };
        assert_eq!((guest.name(), guest.status(1000).as_str()), ("a@b.c", "Invited · 1 day left"));
        assert_eq!(guest.status(1001), "Invited · 23 h left");
        guest.session = "pending".into();
        guest.expires_at = 0;
        assert_eq!(guest.status(1000), "Wants to connect");
    }

    #[test]
    fn a_free_plan_fills_up() {
        let mut list = GuestList { live: 1, ..Default::default() };
        assert!(list.full(), "an old agent that names no limit has one of 1");
        list.paid = true;
        assert!(!list.full() && list.limit().is_none());
    }
}
