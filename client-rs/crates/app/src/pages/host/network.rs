//! How the KVM reaches the network, and Tailscale.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::api::types::Interface;

use super::{actions::chosen_in, form::ask, work::{failed, work}};
use crate::{
    app::{App, lock},
    host::{forms::{self, Act}, view::{self}},
    pages::open_url,
    ui::{AppWindow, Host},
};

pub(super) fn join(app: &Arc<App>, window: &AppWindow) {
    let (network, password) = {
        let host = lock(&app.host);
        let network = view::networks(&host).into_iter().nth(chosen_in(&host, "wifi"));
        (network, host.typed("wifi-password").unwrap_or_default().to_owned())
    };
    let Some(network) = network else { return };
    work(app, window, "Connected the KVM to Wi-Fi", |agent| async move { agent.join_wifi(&network.ssid, &password).await.map_err(failed) });
    lock(&app.host).modes.remove("wifi");
}

pub(super) fn sign_in(app: &Arc<App>, window: &AppWindow) {
    let key = lock(&app.host).typed("auth-key").unwrap_or_default().trim().to_owned();
    let to = app.clone();
    work(app, window, "Signed the KVM in to Tailscale", |agent| async move {
        let status = agent.tailscale_sign_in(&key).await.map_err(failed)?;
        // Without a key the user signs in on a page.
        if !status.logged_in && !status.auth_url.is_empty() {
            to.on_ui(move |app, _| open_url(app, &status.auth_url));
        }
        Ok(())
    });
}

pub(super) fn scan(app: &Arc<App>, window: &AppWindow) {
    let to = app.clone();
    work(app, window, "Scanned for Wi-Fi networks", |agent| async move {
        let found = agent.scan_wifi().await.map_err(failed)?;
        lock(&to.host).networks = found;
        Ok(())
    });
}

/// Asks before the address that was typed is used.
pub(super) fn apply_address(app: &Arc<App>, window: &AppWindow, which: &str) {
    let (interface, config) = {
        let host = lock(&app.host);
        let network = &host.facts.network;
        let (interface, set) = if which == "wifi" { (Interface::Wifi, &network.wifi.config) } else { (Interface::Ethernet, &network.ethernet.config) };
        (interface, view::address_of(&host, &format!("address:{which}"), set))
    };
    match forms::check_address(&config) {
        Ok(()) => ask(app, window, Act::Address(interface, config)),
        Err(problem) => window.global::<Host>().set_problem(problem.into()),
    }
}
