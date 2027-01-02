//! The plan and the licenses.

use slint::ComponentHandle;

use super::parts::{list, row, sentence, when};
use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Row, Sign}, words::tr};

pub(super) fn plan(tier: &str) -> &str {
    match tier {
        "pro" => "Pro",
        "enterprise" => "Enterprise",
        _ => tr!("Free"),
    }
}

pub(super) fn account(window: &AgentWindow, s: &Snapshot) {
    let (page, a, e) = (window.global::<ui::Account>(), &s.account, &s.entitlement);
    page.set_email(if a.logged_in { a.email.as_str() } else { "" }.into());
    page.set_initial(a.email.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into());
    page.set_signing_in(a.login_in_progress);
    page.set_trouble(sentence(&a.last_error));
    let free = !matches!(e.tier.as_str(), "pro" | "enterprise");
    page.set_free(free);
    page.set_paying(e.link_in_progress);
    page.set_plan(plan(&e.tier).into());
    let until = e.expires_at.map(|t| format!(" {}", tr!("Checked again by {}.", when(t.timestamp())))).unwrap_or_default();
    page.set_plan_note(if e.link_in_progress { tr!("Waiting for the payment in your browser…").into() } else if free { tr!("Everything works. Pro adds full colour (4:4:4) and pen tablets.").into() } else { format!("{}{until}", tr!("Full colour (4:4:4) and pen tablets are on.")) }.into());
    page.set_licenses(list(a.licenses.iter().map(|l| {
        let state = match l.status.as_str() {
            "licensed" => tr!("Active"),
            "trial" => tr!("Trial"),
            "trial_used" => tr!("Trial ended"),
            "revoked" => tr!("Revoked"),
            other => other,
        };
        Row { on: l.on_this_device, ..row(&l.identifier, plan(&l.tier), format!("{state} · {}", l.identifier), Sign::Good) }
    })));
}
