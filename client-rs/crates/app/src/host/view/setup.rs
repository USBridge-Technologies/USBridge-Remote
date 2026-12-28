//! How a KVM itself is set up: its network, system and card.

use usbridge_core::api::types::{InfoRow, IpConfig, KvmEvent, WifiNetwork};

use super::{Action, Entry, Row, Section, first, size, texts};
use crate::{host::{Facts, Host}, ui::{Level, Look, Sign}};

const ADDRESS_PARTS: [(&str, &str, &str); 4] =
    [("ip", "IP address", "192.168.1.20"), ("netmask", "Network mask", "255.255.255.0"), ("gateway", "Gateway", "192.168.1.1"), ("dns", "DNS server", "192.168.1.1")];

/// What is typed or chosen for a network interface, over what is set.
pub fn address_of(host: &Host, id: &str, config: &IpConfig) -> IpConfig {
    let fixed = host.modes.get(id).map_or(config.mode == "static", |choice| *choice == 1);
    if !fixed {
        return IpConfig { mode: "dhcp".into(), ..Default::default() };
    }
    let part = |name: &str, set: &str| host.typed(&format!("{id}:{name}")).unwrap_or(set).trim().to_owned();
    IpConfig { mode: "static".into(), ip: part("ip", &config.ip), netmask: part("netmask", &config.netmask), gateway: part("gateway", &config.gateway), dns: part("dns", &config.dns) }
}

fn address(host: &Host, id: &str, config: &IpConfig) -> Vec<Row> {
    let wanted = address_of(host, id, config);
    let fixed = wanted.mode == "static";
    let mut rows = vec![Row::choice(id, "Address", texts(&["Automatic (DHCP)", "Static IPv4"]), usize::from(fixed))];
    if fixed {
        let values = [&wanted.ip, &wanted.netmask, &wanted.gateway, &wanted.dns];
        rows.extend(ADDRESS_PARTS.iter().zip(values).map(|((name, title, example), value)| Row::text(format!("{id}:{name}"), title, value, example)));
    }
    if let Some(last) = rows.last_mut() {
        last.actions.push(Action::new(format!("apply-{id}"), "Apply"));
    }
    rows
}

/// The networks to choose from: the one in use, and what the scan found.
pub fn networks(host: &Host) -> Vec<WifiNetwork> {
    let wifi = &host.facts.network.wifi;
    let mut all: Vec<WifiNetwork> = Vec::new();
    if !wifi.ssid.is_empty() {
        all.push(WifiNetwork { ssid: wifi.ssid.clone(), signal: wifi.signal, connected: wifi.connected, ..Default::default() });
    }
    all.extend(host.networks.iter().filter(|n| !n.ssid.is_empty() && n.ssid != wifi.ssid).cloned());
    all
}

pub(super) fn network(host: &Host) -> Vec<Section> {
    let (lan, wifi) = (&host.facts.network.ethernet, &host.facts.network.wifi);
    let mut wired = Vec::new();
    if lan.available {
        let state = if !lan.connected { "No cable".into() } else if lan.speed.is_empty() { "Connected".into() } else { format!("Connected ({})", lan.speed) };
        let ip = if lan.ip.is_empty() { String::new() } else { format!("IP {} · ", lan.ip) };
        wired.push(Row::status(format!("{}: {state}", lan.interface), format!("{ip}MAC {}", lan.mac)));
        wired.extend(address(host, "address:ethernet", &lan.config));
    }
    let mut air = Vec::new();
    if wifi.available {
        let state = if wifi.connecting { format!("Connecting to {}…", wifi.ssid) } else if wifi.connected { format!("Connected: {} ({}%)", wifi.ssid, wifi.signal) } else { "Not connected".into() };
        let note = if !wifi.connected { wifi.last_error.clone() } else if wifi.ip.is_empty() { String::new() } else { format!("IP {}", wifi.ip) };
        air.push(Row::status(format!("{}: {state}", wifi.interface), note));
        let found = networks(host);
        let chosen = host.remembered("wifi").min(found.len().saturating_sub(1));
        let names = found.iter().map(|n| if n.connected || n.signal <= 0 { n.ssid.clone() } else { format!("{} ({}%)", n.ssid, n.signal) }).collect();
        let held = wifi.connected || wifi.connecting;
        let list = Row::choice("wifi", "Network", names, chosen).actions([Action::new("scan", "Scan")]);
        air.push(if held { list.menu([Entry::new("Disconnect"), Entry::new("Forget")]) } else { list });
        if !found.is_empty() {
            air.push(Row::password("wifi-password", "Password", host.typed("wifi-password").unwrap_or_default(), "Wi-Fi password").actions([Action::new("join", "Connect").strong().locked(wifi.connecting)]));
        }
        air.extend(address(host, "address:wifi", &wifi.config));
    }
    let mut tailscale = Vec::new();
    if let Some(node) = &host.facts.tailscale {
        if node.logged_in {
            let name = first(&[node.dns_name.trim_end_matches('.'), &node.host_name, "Signed in"]);
            tailscale.push(Row { on: true, ..Row::status(name, &node.ip4).detail("Signed in").actions([Action::new("tailscale-out", "Log out…").danger()]) });
        } else {
            tailscale.push(Row::status("Not signed in", if node.auth_url.is_empty() { "" } else { "Waiting for the sign-in in the browser." }));
            tailscale.push(Row::password("auth-key", "Auth Key (Optional)", host.typed("auth-key").unwrap_or_default(), "tskey-auth-…").actions([Action::new("tailscale-in", "Sign in").strong()]));
        }
    }
    vec![Section::new("Ethernet", wired), Section::new("Wi-Fi", air), Section::new("Tailscale", tailscale)]
}

/// What a KVM calls its values, and what they are called here.
const FACTS: [(&str, &str); 8] = [
    ("Temp", "Temperature"), ("CPU", "CPU load"), ("Freq", "CPU clock"), ("RAM", "Memory"), ("Version", "Firmware"),
    ("Serial", "Serial number"), ("Key", "Key fingerprint"), ("Confirm", "Confirm the key at"),
];
const ZONE: &str = "_thermal_zone";

fn fact(row: &InfoRow) -> Row {
    let title = match row.label.strip_suffix(ZONE) {
        Some("cpul") => "Temperature, small cores".into(),
        Some("cpub") => "Temperature, big cores".into(),
        Some("ddr") => "Temperature, memory".into(),
        Some(part) => format!("Temperature, {}", part.to_uppercase()),
        None => FACTS.iter().find(|(label, _)| *label == row.label).map_or_else(|| row.label.clone(), |(_, title)| (*title).into()),
    };
    // "8%", or "140/1024 MB (14%)"
    let share = row.value.split_once('%').and_then(|(before, _)| before.rsplit(['(', ' ']).next()?.parse().ok());
    let level = match row.level.as_str() {
        "warn" | "warning" => Level::Warn,
        "error" | "crit" | "critical" => Level::Error,
        _ => Level::Info,
    };
    Row { share, level, ..Row::new(Look::Setting, "", title).detail(row.value.trim()) }
}

pub(super) fn system(facts: &Facts) -> Vec<Section> {
    let speeds = facts.power.rows.iter().filter(|_| facts.power.available).map(|row| {
        let options = row.steps.iter().map(|s| if s.value == row.stock { format!("{} (stock)", s.label) } else { s.label.clone() }).collect();
        Row::choice(format!("speed:{}", row.key), &row.label, options, row.steps.iter().position(|s| s.value == row.value).unwrap_or(0))
    }).collect();
    let updates = facts.update.iter().flat_map(|u| {
        let busy = u.checking || u.updating;
        let state = if u.updating && u.progress >= 0 { format!("{} {}%", u.status, u.progress) } else { [u.status.as_str(), &u.message].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(": ") };
        let installed = Row::status(format!("Installed: {}", first(&[&u.version, "unknown"])), state);
        let buttons = [Action::new("update", "Check for updates").strong().locked(busy), Action::new("commit", "Commit update").locked(busy)];
        [Row { actions: buttons.into(), ..installed }, Row::hint("The KVM downloads and installs an update it finds, then restarts into it (A/B, with rollback).")]
    }).collect();
    let mut all = vec![Section::new("Power & Performance", speeds), Section::new("Updates", updates)];
    all.extend(facts.about.iter().map(|(title, rows)| Section::new(title, rows.iter().map(fact).collect())));
    all
}

pub(super) fn card(host: &Host) -> Vec<Section> {
    let card = &host.facts.card;
    let slot = if !card.present {
        Row { warning: "Insert a card to store snapshots, ISO images, and backups.".into(), ..Row::status("No SD card in the slot.", "") }.detail("Empty")
    } else if card.formatting {
        Row::status("microSD", &card.format_step).detail("Formatting…")
    } else if card.mounted && card.total_bytes > 0 {
        let row = Row::status(format!("microSD · {}", size(card.total_bytes)), format!("{} used · {} free", size(card.used_bytes), size(card.free_bytes))).detail("Mounted");
        Row { on: true, share: Some(card.used_bytes as f32 * 100.0 / card.total_bytes as f32), ..row }
    } else {
        Row::status("microSD", first(&[&card.format_error, "Format it to use it."])).detail("Not usable")
    };
    let slot = Row { sign: Sign::Card, ..slot };
    let slot = if card.present && card.format_allowed && !card.formatting { slot.actions([Action::new("format", "Format…").danger()]) } else { slot };
    let mut timing = Vec::new();
    if card.present {
        let now = &card.snapshots;
        let number = |id: &str, title: &str, about: &str, value: u32, unit: &str| Row { unit: unit.into(), ..Row::text(id, title, host.typed(id).map_or_else(|| value.to_string(), str::to_owned), "").detail(about) };
        timing.push(number("quiet", "Idle delay", "Snapshot after inactivity without writes", now.quiet_period_sec, "sec"));
        timing.push(number("interval", "Max interval", "Snapshot at least every N minutes while writing", now.max_snapshot_interval_sec / 60, "min").actions([Action::new("timing", "Save").strong()]));
    }
    vec![Section::new("", vec![slot]), Section::new("Snapshots", timing)]
}

pub(super) fn events(facts: &Facts) -> Vec<Section> {
    let row = |e: &KvmEvent| Row::new(Look::Event, "", first(&[&e.short_desc, &e.detail_desc])).note(&e.timestamp).detail(e.kind.to_uppercase());
    vec![Section { count: facts.events.len().to_string(), actions: vec![Action::new("export-events", "Export KVM log"), Action::new("refresh", "Refresh")], ..Section::new("", facts.events.iter().map(row).collect()) }]
}

/// The event log as a file, the oldest first.
pub fn events_text(events: &[KvmEvent]) -> String {
    events.iter().rev().map(|e| {
        let more = if e.detail_desc.is_empty() || e.detail_desc == e.short_desc { String::new() } else { format!(": {}", e.detail_desc) };
        format!("{} [{}] {}{more}\n", e.timestamp, e.kind.to_uppercase(), e.short_desc)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::{super::{sections, tests::{host, row}}, *};
    use crate::ui::HostPage;

    #[test]
    fn events_are_written_in_their_order() {
        let event = |at: &str, short: &str, detail: &str| KvmEvent { timestamp: at.into(), kind: "device".into(), short_desc: short.into(), detail_desc: detail.into() };
        let text = events_text(&[event("2", "Disk off", "Disk off"), event("1", "Disk on", "Device a.iso connected")]);
        assert_eq!(text, "1 [DEVICE] Disk on: Device a.iso connected\n2 [DEVICE] Disk off\n");
    }

    #[test]
    fn an_address_is_edited_in_place() {
        let mut kvm = host("USBridge", Vec::new());
        kvm.facts.network.ethernet.available = true;
        let page = sections(&kvm, HostPage::Network);
        assert_eq!((page[0].rows.len(), page[0].rows[1].actions[0].id.as_str()), (2, "apply-address:ethernet"));
        kvm.modes.insert("address:ethernet".into(), 1);
        kvm.typing.insert("address:ethernet:ip".into(), " 10.0.0.30 ".into());
        assert_eq!(sections(&kvm, HostPage::Network)[0].rows.len(), 6);
        assert_eq!(address_of(&kvm, "address:ethernet", &IpConfig::default()).ip, "10.0.0.30");
    }

    #[test]
    fn what_a_kvm_says_of_itself_has_plain_names() {
        let mut kvm = host("USBridge", Vec::new());
        let said = |label: &str, value: &str, level: &str| InfoRow { label: label.into(), value: value.into(), level: level.into() };
        let serial = "5".repeat(32);
        kvm.facts.about = vec![("Info".into(), vec![said("CPU", "8%", "ok"), said("Serial", &serial, ""), said("RAM", "140/1024 MB (14%)", ""), said("Confirm", "example.com", "warn"), said("npu_thermal_zone", "47°C", "ok"), said("New", "x", "")])];
        let page = sections(&kvm, HostPage::System);
        let names: Vec<_> = page[0].rows.iter().map(|r| r.title.as_str()).collect();
        assert_eq!((page.len(), names), (1, vec!["CPU load", "Serial number", "Memory", "Confirm the key at", "Temperature, NPU", "New"]));
        assert_eq!(page[0].rows.iter().map(|r| r.share).collect::<Vec<_>>(), [Some(8.0), None, Some(14.0), None, None, None]);
        assert!(page[0].rows[3].level == Level::Warn && page[0].rows[0].level == Level::Info);
    }

    #[test]
    fn a_wifi_password_is_asked_for_once_there_is_a_network() {
        let mut kvm = host("USBridge", Vec::new());
        kvm.facts.network.wifi.available = true;
        assert!(sections(&kvm, HostPage::Network)[0].rows.iter().all(|r| r.id != "wifi-password"));
        kvm.networks = vec![WifiNetwork { ssid: "Home".into(), signal: 70, ..Default::default() }];
        let page = sections(&kvm, HostPage::Network);
        assert_eq!(row(&page, "wifi").options, ["Home (70%)"]);
        assert_eq!(row(&page, "wifi-password").actions[0].id, "join");
    }
}
