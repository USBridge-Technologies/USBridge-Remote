//! The network card that a KVM is for the machine.

use usbridge_core::api::types::DeviceInfo;

use super::port::guarded;
use crate::{
    host::{Host, devices::{self, Kind}, view::Row},
    ui::Sign,
};

/// The last only on a KVM that has a setup network.
const NETWORK_MODES: [(&str, &str); 5] =
    [("auto", "Automatic"), ("wifirouter", "Share Wi-Fi"), ("etherouter", "Share Ethernet"), ("etherbridge", "Bridge Ethernet"), ("usbsetup", "Setup network")];

/// The ways a KVM offers, each with its name.
pub fn network_modes(info: &DeviceInfo) -> &'static [(&'static str, &'static str)] {
    if info.setup_network { &NETWORK_MODES } else { &NETWORK_MODES[..4] }
}

pub fn network_mode(index: usize) -> &'static str {
    NETWORK_MODES[index.min(NETWORK_MODES.len() - 1)].0
}

pub(super) fn lan(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    if !facts.is_kvm() {
        return Vec::new();
    }
    let card = devices::find(&facts.devices, Kind::Network);
    let offered = network_modes(&facts.devices);
    let mode = card.and_then(|d| offered.iter().position(|(id, _)| *id == devices::variant(d))).unwrap_or_else(|| host.remembered("network"));
    let row = Row::device(Sign::Network, "network", "Network Card").tag("RNDIS", false).switch(card.is_some()).options(offered.iter().map(|(_, name)| (*name).to_owned()).collect(), mode);
    vec![guarded(facts, row, Kind::Network, if network_mode(mode) == "usbsetup" { "setup_net" } else { "rndis" })]
}
