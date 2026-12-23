use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_agent_admin::types::{Policy, Share};

use super::{copy, on};
use crate::{app::{App, lock}, show, ui::{Access, AgentWindow, Dialog}, words::tr};

const HOUR: i64 = 3600;
const LASTS: [i64; 5] = [HOUR, 8 * HOUR, 24 * HOUR, 7 * 24 * HOUR, 30 * 24 * HOUR];

/// How long a new token lasts, in the order of the form; 0 is for ever.
fn lasting(choice: i32) -> i64 {
    usize::try_from(choice - 1).ok().and_then(|i| LASTS.get(i)).copied().unwrap_or(0)
}

/// The new end of a token that had `old`: kept, moved, or none.
fn new_end(choice: i32, old: i64, now: i64) -> i64 {
    match lasting(choice) {
        0 if choice == 0 => old,
        0 => 0,
        seconds => now + seconds,
    }
}

fn open_form(app: &App, window: &AgentWindow, share: Option<Share>) {
    let page = window.global::<Access>();
    let policy = share.as_ref().map_or_else(Policy::operator, Share::rights);
    show::rights(window, &policy);
    page.set_editing(share.is_some());
    page.set_name(share.as_ref().map(Share::name).unwrap_or_default().into());
    page.set_expiry(0);
    page.set_consent(share.as_ref().is_some_and(|s| s.require_consent));
    let mut forms = lock(&app.forms);
    forms.policy = policy;
    forms.share = share;
    drop(forms);
    app.open(window, Dialog::Share);
}

fn find(app: &App, id: &str) -> Option<Share> {
    app.snapshot()?.slow.shares.iter().find(|s| s.id == id).cloned()
}

fn change(app: &App, window: &AgentWindow, change: impl FnOnce(&mut Policy)) {
    let mut forms = lock(&app.forms);
    change(&mut forms.policy);
    show::rights(window, &forms.policy);
}

fn save(app: &Arc<App>, window: &AgentWindow) {
    let page = window.global::<Access>();
    let (admin, pin) = (app.admin.clone(), app.pin());
    let (name, choice, consent) = (page.get_name().trim().to_owned(), page.get_expiry(), page.get_consent());
    let (share, policy) = {
        let forms = lock(&app.forms);
        (forms.share.clone(), forms.policy.clone())
    };
    match share {
        Some(old) => {
            let expires_at = new_end(choice, old.expires_at, chrono::Utc::now().timestamp());
            let share = Share { label: name, policy: Some(policy), require_consent: consent, expires_at, ..old };
            app.run_dialog(window, async move { admin.change_share(&pin, &share).await }, |_, _, ()| {});
        }
        None => app.run_dialog(window, async move { admin.create_share(&pin, &name, &policy, lasting(choice), consent).await }, |app, window, token| {
            window.global::<Access>().set_new_token(token.into());
            app.open(window, Dialog::Token);
        }),
    }
}

fn remove(app: &Arc<App>, window: &AgentWindow, id: &str) {
    let Some(share) = find(app, id) else { return };
    let (admin, pin) = (app.admin.clone(), app.pin());
    let live = share.live(chrono::Utc::now().timestamp());
    if live {
        app.ask(window, tr!("Take access from {}?", share.name()), tr!("Their token stops working and a running session ends."), tr!("Take access"), async move { admin.revoke_share(&pin, &share.id).await });
    } else {
        app.ask(window, tr!("Remove {} from the list?", share.name()), tr!("The token does not work already."), tr!("Remove"), async move { admin.delete_share(&pin, &share.id).await });
    }
}

fn set_security(app: &Arc<App>, window: &AgentWindow, always: Option<bool>, master_off: Option<bool>) {
    app.with_pin(window, true, move |app, window| {
        let Some(snapshot) = app.snapshot() else { return };
        let (admin, pin, now) = (app.admin.clone(), app.pin(), snapshot.security);
        let work = async move { admin.set_security(&pin, always.unwrap_or(now.always_require), master_off.unwrap_or(now.disable_master_remote)).await };
        if master_off == Some(true) {
            app.ask(window, tr!("Refuse the main token?").into(), tr!("Clients that use it, your own included, can no longer connect. Make them a token here first."), tr!("Refuse it"), work);
        } else {
            app.run(work);
        }
    });
}

pub fn bind(app: &Arc<App>, window: &AgentWindow) {
    on!(app, window, Access, on_add, |app, w| app.with_pin(w, false, |app, window| open_form(app, window, None)));
    on!(app, window, Access, on_edit, |app, w, id| app.with_pin(w, false, move |app, window| {
        if let Some(share) = find(app, &id) {
            open_form(app, window, Some(share));
        }
    }));
    on!(app, window, Access, on_remove, |app, w, id| app.with_pin(w, false, move |app, window| remove(app, window, &id)));
    on!(app, window, Access, on_copy_token, |app, w, id| app.with_pin(w, false, move |app, _window| {
        if let Some(token) = find(app, &id).and_then(|s| s.token()) {
            copy(app, &token);
        }
    }));
    on!(app, window, Access, on_pick_preset, |app, w, index| change(app, w, |policy| {
        if let Some(ready) = show::preset_policy(index as usize) {
            // Devices allowed one by one are not part of any ready-made set.
            let devices = std::mem::take(&mut policy.usb.allowed_vid_pids);
            *policy = ready;
            policy.usb.allowed_vid_pids = devices;
        }
    }));
    on!(app, window, Access, on_set_right, |app, w, index, on| change(app, w, |policy| show::set_right(policy, index as usize, on)));
    on!(app, window, Access, on_set_usb, |app, w, index, on| change(app, w, |policy| show::set_usb(policy, index as usize, on)));
    on!(app, window, Access, on_save, |app, w| save(app, w));

    on!(app, window, Access, on_pair, |app, w| {
        w.global::<Access>().set_code(Default::default());
        app.open(w, Dialog::Moonlight);
    });
    on!(app, window, Access, on_send_code, |app, w| {
        let (admin, code) = (app.admin.clone(), w.global::<Access>().get_code().trim().to_owned());
        app.run_dialog(w, async move { admin.moonlight_pin(&code).await }, |app, _, ()| app.notify(tr!("The client is paired.")));
    });
    on!(app, window, Access, on_unpair, |app, w, id| {
        let admin = app.admin.clone();
        app.ask(w, tr!("Remove this client?").into(), tr!("It has to be paired again to connect."), tr!("Remove"), async move { admin.unpair(&id).await });
    });

    on!(app, window, Access, on_set_always_ask, |app, w, on| set_security(app, w, Some(on), None));
    on!(app, window, Access, on_set_master_off, |app, w, on| set_security(app, w, None, Some(on)));
    on!(app, window, Access, on_change_pin, |app, w| {
        let page = w.global::<Access>();
        page.set_old_pin(Default::default());
        page.set_new_pin(Default::default());
        app.open(w, Dialog::NewPin);
    });
    on!(app, window, Access, on_save_pin, |app, w| {
        let page = w.global::<Access>();
        let (admin, old, new) = (app.admin.clone(), page.get_old_pin().to_string(), page.get_new_pin().to_string());
        app.run_dialog(w, async move { admin.set_pin(&old, &new).await.map(|()| new) }, |app, window, pin| {
            app.remember_pin(pin);
            let page = window.global::<Access>();
            page.set_old_pin(Default::default());
            page.set_new_pin(Default::default());
        });
    });
    on!(app, window, Access, on_remove_pin, |app, w| app.with_pin(w, true, |app, window| {
        let (admin, pin, me) = (app.admin.clone(), app.pin(), app.clone());
        app.ask(window, tr!("Remove the PIN?").into(), tr!("Anyone at this computer can then change who has access."), tr!("Remove"), async move {
            admin.set_pin(&pin, "").await?;
            me.remember_pin(String::new());
            Ok(())
        });
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_keeps_the_end_unless_told() {
        assert_eq!(new_end(0, 500, 100), 500);
        assert_eq!(new_end(1, 500, 100), 100 + HOUR);
        assert_eq!(new_end(6, 500, 100), 0, "never");
        assert_eq!((lasting(0), lasting(5)), (0, 30 * 24 * HOUR));
    }
}
