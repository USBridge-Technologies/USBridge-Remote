//! Who may connect.

use chrono::Utc;
use slint::ComponentHandle;

use super::{parts::{list, row, when}, rights::describe};
use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Row, Sign}, words::tr};

pub(super) fn access(window: &AgentWindow, s: &Snapshot) {
    let page = window.global::<ui::Access>();
    let now = Utc::now().timestamp();
    page.set_shares(list(s.slow.shares.iter().map(|share| {
        let (tag, sign) = match (share.revoked_at != 0, share.expired(now)) {
            (true, _) => (tr!("Revoked"), Sign::Off),
            (_, true) => (tr!("Ended"), Sign::Off),
            _ if s.guests.iter().any(|g| g.share_id == share.id) => (tr!("Connected"), Sign::Good),
            _ => (tr!("Active"), Sign::Good),
        };
        let mut note = vec![describe(&share.rights()).to_owned()];
        if share.live(now) && share.expires_at != 0 {
            note.push(tr!("until {}", when(share.expires_at)));
        }
        note.push(if share.last_seen_at == 0 { tr!("not used yet").into() } else { tr!("last used {}", when(share.last_seen_at)) });
        Row { tag: tag.into(), on: share.live(now) && share.token().is_some(), ..row(&share.id, share.name(), note.join(" · "), sign) }
    })));
    let budget = &s.slow.budget;
    page.set_full(budget.limit > 0 && budget.used >= budget.limit);
    page.set_budget(match budget.limit {
        0 => String::new(),
        limit if budget.paid => tr!("{} of {} in use.", budget.used, limit),
        limit => tr!("{} of {} in use; Pro allows more.", budget.used, limit),
    }.into());
    page.set_moonlight(list(s.slow.moonlight.iter().map(|c| row(&c.uuid, if c.name.is_empty() { &c.uuid } else { &c.name }.as_str(), "", Sign::Good))));
    page.set_always_ask(s.security.always_require);
    page.set_master_off(s.security.disable_master_remote);
}
