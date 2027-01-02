//! The pages about the machine itself: its devices, and a KVM's settings.

mod actions;
mod drawing;
mod events;
mod form;
mod gamepad;
mod network;
mod page;
mod power;
mod profile;
mod screens;
mod sound;
mod storage;
mod work;

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::api::AgentClient;

pub use self::{drawing::fill, page::{copied, show_images, show_uplinks, show_usb}, work::exchange};
use self::page::visit;
use crate::{
    app::{App, lock},
    host::{Host as State, devices::{self}, view::{self}},
    pages::{kvm, machines, on, scripts, session, snapshots},
    ui::{AppWindow, Host, HostPage, HostPort},
};

pub fn agent(app: &App) -> Option<AgentClient> {
    app.remote.target()?.agent.clone()
}

/// A session with a machine begins.
pub fn meet(app: &Arc<App>, window: &AppWindow) {
    *lock(&app.host) = State::default();
    let global = window.global::<Host>();
    global.set_page(HostPage::Control);
    global.set_kvm(false);
    let agent = agent(app);
    global.set_available(agent.is_some());
    let Some(agent) = agent else { return };
    let (app, key) = (app.clone(), lock(&app.opened).as_ref().map(|c| c.sync_key()));
    app.runtime.clone().spawn(async move {
        let Ok(info) = agent.device_info().await else { return };
        app.on_ui(move |app, window| {
            let kvm = devices::is_kvm(&info);
            window.global::<Host>().set_kvm(kvm);
            session::show_bar(&app.settings().toolbar, window);
            if kvm {
                kvm::meet(app, agent.clone());
                scripts::meet(app, agent);
            }
            if key.is_some_and(|key| app.sync.book.identify(&key, &info.agent_os, &info.agent_protocol)) {
                machines::changed(app, window);
            }
        });
    });
}

/// The session is over.
pub fn leave(app: &App, window: &AppWindow) {
    scripts::leave(app, window);
    kvm::leave(app, window);
    snapshots::leave(app, window);
    let global = window.global::<Host>();
    global.set_page(HostPage::Control);
    global.set_drawer(false);
    global.set_available(false);
    global.set_port(HostPort::default());
    let mut host = lock(&app.host);
    // A higher count ends the reading.
    *host = State { visit: host.visit + 1, ..Default::default() };
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Host, on_open, |app, w, page| {
        session::page_opened(app, w, page == HostPage::Control);
        visit(app, w, page);
    });
    on!(app, window, Host, on_type, |app, w, id, text| {
        let mut host = lock(&app.host);
        host.typing.insert(id.into(), text.into());
        // The box has it already: nothing to draw.
        host.shown = view::sections(&host, w.global::<Host>().get_page());
    });
    actions::bind(app, window);
    form::bind(app, window);
    power::bind(app, window);
}
