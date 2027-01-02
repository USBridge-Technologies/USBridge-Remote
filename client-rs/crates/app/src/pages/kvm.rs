//! What the bar and the menu of all tools have of a KVM: the network it gives
//! the machine, and its card.

use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;
use tokio::sync::Notify;
use usbridge_core::{activity::{Category, Entry}, api::{AgentClient, types::{DeviceInfo, SdCard}}};

use super::on;
use crate::{
    app::{App, lock},
    host::{devices::{self, Kind}, view},
    ui::{AppWindow, Host, HostCard, Session},
};

const PAUSE: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct State {
    /// A higher count ends the reading for an earlier session.
    session: u64,
    wake: Arc<Notify>,
}

fn restart(app: &App) -> (u64, Arc<Notify>) {
    let mut state = lock(&app.kvm);
    state.wake.notify_one();
    *state = State { session: state.session + 1, ..Default::default() };
    (state.session, state.wake.clone())
}

/// A session with a KVM begins.
pub fn meet(app: &Arc<App>, agent: AgentClient) {
    let (session, wake) = restart(app);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        while lock(&app.kvm).session == session {
            let (info, card) = tokio::join!(agent.device_info(), agent.sd_card());
            app.on_ui(move |app, window| {
                if lock(&app.kvm).session != session {
                    return;
                }
                if let Ok(info) = info {
                    show_network(window, &info);
                }
                if let Ok(card) = card {
                    window.global::<Host>().set_card(shown(&card));
                }
            });
            tokio::select! {
                () = wake.notified() => {}
                () = usbridge_rt::sleep(PAUSE) => {}
            }
        }
    });
}

/// The session is over.
pub fn leave(app: &App, window: &AppWindow) {
    restart(app);
    let global = window.global::<Host>();
    global.set_networks(Default::default());
    global.set_network(0);
    global.set_network_on(false);
    global.set_card(HostCard::default());
}

fn show_network(window: &AppWindow, info: &DeviceInfo) {
    let global = window.global::<Host>();
    let offered = view::network_modes(info);
    let names: Vec<slint::SharedString> = offered.iter().map(|(_, name)| (*name).into()).collect();
    global.set_networks(names.as_slice().into());
    let card = devices::find(info, Kind::Network);
    global.set_network_on(card.is_some());
    // While there is none, the one chosen last stays.
    if let Some(mode) = card.and_then(|d| offered.iter().position(|(id, _)| *id == devices::variant(d))) {
        global.set_network(mode as i32);
    }
}

fn shown(card: &SdCard) -> HostCard {
    if !card.present || card.total_bytes == 0 {
        return HostCard { free: if card.present { "Not usable" } else { "Not inserted" }.into(), ..Default::default() };
    }
    let share = card.used_bytes as f32 * 100.0 / card.total_bytes as f32;
    HostCard {
        usable: true,
        used: format!("{} / {}", view::size(card.used_bytes), view::size(card.total_bytes)).into(),
        free: format!("{} free", view::size(card.free_bytes)).into(),
        percent: format!("{share:.1}%").into(),
        share,
    }
}

/// Connects the network in the chosen way, or disconnects it.
fn change(app: &Arc<App>, window: &AppWindow, on: bool) {
    let global = window.global::<Host>();
    let Some(agent) = super::host::agent(app).filter(|_| !global.get_network_busy()) else { return };
    global.set_network_busy(true);
    let start = on.then(|| devices::network(view::network_mode(global.get_network().max(0) as usize)));
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let done = super::host::exchange(&agent, |d| devices::kind(d) == Kind::Network, start).await;
        app.on_ui(move |app, window| {
            window.global::<Host>().set_network_busy(false);
            match done {
                Ok(()) => app.record(Entry::user(Category::Settings, if on { "Connected a device" } else { "Disconnected a device" }, window.global::<Session>().get_machine().as_str())),
                Err(error) => app.notify(error),
            }
            lock(&app.kvm).wake.notify_one();
        });
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Host, on_look, |app, _w| lock(&app.kvm).wake.notify_one());
    on!(app, window, Host, on_share_network, |app, w, on| change(app, w, on));
    on!(app, window, Host, on_choose_network, |app, w, mode| {
        let global = w.global::<Host>();
        global.set_network(mode);
        if global.get_network_on() {
            change(app, w, true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_says_how_full_it_is() {
        let card = shown(&SdCard { present: true, total_bytes: 4 << 30, used_bytes: 1 << 30, free_bytes: 3 << 30, ..Default::default() });
        assert_eq!([&card.used, &card.free, &card.percent].map(|t| t.as_str()), ["1.0 GB / 4.0 GB", "3.0 GB free", "25.0%"]);
        assert!(card.usable && card.share == 25.0);
        let none = shown(&SdCard::default());
        assert!(!none.usable && none.free == "Not inserted");
        assert_eq!(shown(&SdCard { present: true, ..Default::default() }).free, "Not usable");
    }
}
