//! The dialog that gives others access to a machine.

use std::{sync::Arc, time::Duration};

use slint::{ComponentHandle, Model};
use usbridge_core::{
    activity::{Category, Entry},
    api::{AgentClient, ApiError, types::{GuestInvite, GuestList}},
    connection::SavedConnection,
    guests::{self, OPERATOR, PRESETS, Rights},
    route::Router,
};

use super::{copy, machines::find, on, open_dialog};
use crate::{app::{App, lock}, model, ui::{AppWindow, Dialog, GuestAct, GuestRow, Shell, Sharing}};

/// The choices of "Access for" in seconds; 0 is without an end.
const LASTS: [i64; 5] = [3600, 24 * 3600, 7 * 24 * 3600, 30 * 24 * 3600, 0];
const A_DAY: i32 = 1;
/// A guest who asks to be let in should not wait long to be seen.
const REFRESH: Duration = Duration::from_secs(5);

/// The machine the dialog is about, with a number for each time it opens.
#[derive(Clone, Default)]
pub struct Shared {
    visit: u64,
    connection: SavedConnection,
}

fn why(error: &ApiError) -> String {
    let text = match error {
        ApiError::Unsupported => "This agent does not support guests. Update it to share access.",
        ApiError::Refused { message, .. } => match message.as_str() {
            "free_limit" => "The free plan allows one guest at a time.",
            "invalid_guest" => "The agent does not accept this e-mail address.",
            "rate_limit" => "Too many invitations. Try again later.",
            "cloud_unavailable" => "The machine cannot reach the USBridge server to send the invitation.",
            "tailscale_key_required" | "tailscale_key_invalid" | "tailnet_unavailable" => "The machine could not set up the network for guests.",
            "guest_access_off" => "Guest access is switched off on this machine.",
            _ => return error.to_string(),
        },
        _ => return error.to_string(),
    };
    text.into()
}

async fn agent(app: &App, connection: &SavedConnection) -> Result<AgentClient, String> {
    let host = match connection.dial_host() {
        Some(host) => app.tailnet.route(host).await,
        None => None,
    };
    host.map(|host| AgentClient::new(&host, &connection.master_key)).ok_or_else(|| "The machine cannot be reached now.".into())
}

/// Whether the dialog is still open for what was asked.
fn is_open(app: &App, window: &AppWindow, visit: u64) -> bool {
    window.global::<Shell>().get_dialog() == Dialog::Share && lock(&app.sharing).visit == visit
}

fn chosen(global: &Sharing) -> Rights {
    let model = global.get_rights();
    std::array::from_fn(|i| model.row_data(i).unwrap_or_default())
}

fn choose(global: &Sharing, rights: Rights) {
    model::update(&global.get_rights(), rights.to_vec(), |m| global.set_rights(m));
    global.set_preset(PRESETS.iter().position(|p| *p == rights).map_or(-1, |i| i as i32));
}

fn show(global: &Sharing, answer: Result<GuestList, String>) {
    let known = answer.is_ok();
    let (list, note) = match answer {
        Ok(list) => (list, "No guests invited yet".into()),
        Err(error) => (GuestList::default(), error),
    };
    let now = chrono::Utc::now().timestamp();
    let rows = list.guests.iter().filter(|g| g.live).map(|g| GuestRow {
        id: g.id.as_str().into(),
        name: g.name().into(),
        status: g.status(now).into(),
        waits: g.waits(),
        connected: g.connected(),
    });
    model::update(&global.get_guests(), rows.collect(), |m| global.set_guests(m));
    global.set_note(note.into());
    global.set_known(known);
    global.set_paid(list.paid);
    global.set_full(list.full());
    global.set_count(match list.limit() {
        _ if !known => String::new(),
        Some(limit) => format!("{}/{limit}", list.live),
        None => list.live.to_string(),
    }.into());
}

async fn load(app: &Arc<App>, shared: &Shared) {
    let answer = match agent(app, &shared.connection).await {
        Ok(agent) => agent.guests().await.map_err(|e| why(&e)),
        Err(error) => Err(error),
    };
    let visit = shared.visit;
    app.on_ui(move |app, w| if is_open(app, w, visit) { show(&w.global(), answer) });
}

fn open(app: &Arc<App>, window: &AppWindow, row: i32) {
    let Some((_, connection)) = find(app, row) else { return };
    let global = window.global::<Sharing>();
    global.set_name(connection.name.as_str().into());
    global.set_email(Default::default());
    global.set_link(Default::default());
    global.set_lasts(A_DAY);
    global.set_asks(false);
    global.set_sending(false);
    choose(&global, PRESETS[OPERATOR]);
    show(&global, Err("Asking the machine…".into()));
    open_dialog(window, Dialog::Share);
    let shared = {
        let mut shared = lock(&app.sharing);
        *shared = Shared { visit: shared.visit + 1, connection };
        shared.clone()
    };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        loop {
            load(&app, &shared).await;
            usbridge_rt::sleep(REFRESH).await;
            let (tell, open) = tokio::sync::oneshot::channel();
            app.on_ui(move |app, w| { let _ = tell.send(is_open(app, w, shared.visit)); });
            if !open.await.unwrap_or(false) {
                break;
            }
        }
    });
}

fn invite(app: &Arc<App>, window: &AppWindow) {
    let (shell, global) = (window.global::<Shell>(), window.global::<Sharing>());
    let email = global.get_email().trim().to_owned();
    if !email.split_once('@').is_some_and(|(name, host)| !name.is_empty() && !host.is_empty()) || email.contains([' ', ',', ';']) {
        return shell.set_dialog_error("Enter the e-mail address of one guest.".into());
    }
    let invitation = GuestInvite {
        email: email.clone(),
        policy: guests::policy(&chosen(&global)),
        expires_in: LASTS.get(global.get_lasts() as usize).copied().unwrap_or(LASTS[A_DAY as usize]),
        require_consent: global.get_asks(),
    };
    shell.set_dialog_error(Default::default());
    global.set_link(Default::default());
    global.set_sending(true);
    let (app, shared) = (app.clone(), lock(&app.sharing).clone());
    app.runtime.clone().spawn(async move {
        let done = match agent(&app, &shared.connection).await {
            Ok(agent) => agent.invite(&invitation).await.map_err(|e| why(&e)),
            Err(error) => Err(error),
        };
        if done.is_ok() {
            app.record(Entry::user(Category::Connection, "Invited a guest", shared.connection.name.clone()));
        }
        let visit = shared.visit;
        app.on_ui(move |app, w| {
            let (shell, global, open) = (w.global::<Shell>(), w.global::<Sharing>(), is_open(app, w, visit));
            if open {
                global.set_sending(false);
            }
            match done {
                Ok(sent) => {
                    if open {
                        global.set_email(Default::default());
                    }
                    if sent.mail_sent {
                        app.notify(format!("Invitation sent to {email}"));
                    } else if open {
                        global.set_link(sent.invite_url.into());
                    } else {
                        app.notify(format!("The invitation for {email} could not be mailed"));
                    }
                }
                Err(error) if open => shell.set_dialog_error(error.into()),
                Err(error) => app.notify(error),
            }
            super::activity::refresh(app, w);
        });
        load(&app, &shared).await;
    });
}

fn act(app: &Arc<App>, window: &AppWindow, id: String, act: GuestAct) {
    window.global::<Shell>().set_dialog_error(Default::default());
    let (app, shared) = (app.clone(), lock(&app.sharing).clone());
    app.runtime.clone().spawn(async move {
        let done = match agent(&app, &shared.connection).await {
            Ok(agent) => match act {
                GuestAct::Allow => agent.answer_guest(&id, true).await,
                GuestAct::Deny => agent.answer_guest(&id, false).await,
                GuestAct::Disconnect => agent.end_guest_session(&id).await,
                GuestAct::Remove => agent.revoke_guest(&id).await,
            }.map_err(|e| why(&e)),
            Err(error) => Err(error),
        };
        if let Err(error) = done {
            let visit = shared.visit;
            app.on_ui(move |app, w| if is_open(app, w, visit) { w.global::<Shell>().set_dialog_error(error.into()) });
        }
        load(&app, &shared).await;
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Sharing>();
    choose(&global, PRESETS[OPERATOR]);
    on!(app, window, Sharing, on_open, |app, w, row| open(app, w, row));
    on!(app, window, Sharing, on_pick_preset, |_app, w, index| if let Some(rights) = PRESETS.get(index as usize) { choose(&w.global(), *rights) });
    on!(app, window, Sharing, on_set_right, |_app, w, index, on| {
        let global = w.global::<Sharing>();
        let mut rights = chosen(&global);
        if let Some(right) = rights.get_mut(index as usize) {
            *right = on;
        }
        choose(&global, rights);
    });
    on!(app, window, Sharing, on_invite, |app, w| invite(app, w));
    on!(app, window, Sharing, on_act, |app, w, id, what| act(app, w, id.into(), what));
    on!(app, window, Sharing, on_copy_invitation, |app, w| copy(app, w.global::<Sharing>().get_link().into(), "Invitation copied"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_told_in_words() {
        let refused = |code: &str| why(&ApiError::Refused { status: 402, message: code.into() });
        assert_eq!(refused("free_limit"), "The free plan allows one guest at a time.");
        assert_eq!(refused("something new"), "something new");
        assert!(why(&ApiError::Unsupported).contains("Update it"));
    }
}
