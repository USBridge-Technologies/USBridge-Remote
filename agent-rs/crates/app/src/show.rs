//! Puts a snapshot on the screens.

use std::rc::Rc;

use chrono::{DateTime, Local, Utc};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel};
use usbridge_agent_admin::types::*;

use crate::{scale, snapshot::Snapshot, ui::{self, AgentWindow, Row, Shell, Sign, Streamer}, words::{self, text, tr}};

pub const POWER_MODES: [&str; 5] = ["max", "consistent", "adaptive", "optimal", "driver"];
const RIGHTS: [(Caps, &str, &str); 14] = [
    (Caps::VIEW, text!("See the screen"), ""),
    (Caps::AUDIO, text!("Hear the sound"), ""),
    (Caps::INPUT, text!("Mouse and keyboard"), ""),
    (Caps::PEN, text!("Pen tablet"), ""),
    (Caps::GAMEPAD, text!("Gamepads"), ""),
    (Caps::CLIPBOARD_IN, text!("Paste into this computer"), ""),
    (Caps::CLIPBOARD_OUT, text!("Copy out of this computer"), ""),
    (Caps::FILES, text!("Transfer files"), ""),
    (Caps::USB, text!("USB devices"), text!("Of the kinds chosen below")),
    (Caps::DISKS, text!("Disks and disk images"), ""),
    (Caps::DISPLAY, text!("Virtual displays"), ""),
    (Caps::VIDEO_SETTINGS, text!("Video settings"), ""),
    (Caps::DISPLAY_MAIN, text!("Choose the main display"), ""),
    (Caps::DISPLAY_EXCLUSIVE, text!("Turn the other displays off"), ""),
];
const USB: [(&str, &str); 5] = [
    (text!("Mice, keyboards and 3D mice"), ""),
    (text!("Pen tablets"), ""),
    (text!("Sound"), ""),
    (text!("Flash drives and disks"), ""),
    (text!("Everything else"), text!("Such as license dongles and adapters")),
];

pub(crate) fn list<T: Clone + 'static>(rows: impl IntoIterator<Item = T>) -> ModelRc<T> {
    Rc::new(VecModel::from_iter(rows)).into()
}

fn when(time: i64) -> String {
    DateTime::<Utc>::from_timestamp(time, 0).map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn row(key: &str, title: impl Into<SharedString>, note: impl Into<SharedString>, sign: Sign) -> Row {
    Row { key: key.into(), title: title.into(), note: note.into(), sign, ..Default::default() }
}

/// The code a camera reads, with the quiet edge around it.
pub fn qr(text: &str) -> Option<Image> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let code = QrCode::encode_text(text, QrCodeEcc::Low).ok()?;
    let edge = 2;
    let side = code.size() + 2 * edge;
    let pixels: Vec<u8> = (0..side * side).flat_map(|i| [if code.get_module(i % side - edge, i / side - edge) { 0 } else { 255 }; 3]).collect();
    Some(Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&pixels, side as u32, side as u32)))
}

pub fn disconnected(window: &AgentWindow, why: &str) {
    let shell = window.global::<Shell>();
    shell.set_trouble(format!("{why} {}", tr!("This window opens by itself once it runs.")).into());
    shell.set_connected(false);
    shell.set_dialog(ui::Dialog::None);
}

/// Hides everything while a guest with limited rights is connected.
pub fn locked(window: &AgentWindow, s: &Snapshot, unlocked: bool) -> bool {
    let shell = window.global::<Shell>();
    let lock = !s.guests.is_empty() && !unlocked;
    if lock && !shell.get_locked() {
        shell.set_dialog(ui::Dialog::None);
        shell.set_dialog_error(Default::default());
        shell.set_pin(Default::default());
        window.global::<ui::Overview>().set_code_shown(false);
    }
    shell.set_locked_for(s.guests.iter().map(Guest::name).collect::<Vec<_>>().join(", ").into());
    shell.set_locked(lock);
    window.global::<ui::Access>().set_pin_set(s.security.configured);
    lock
}

pub fn snapshot(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
    let shell = window.global::<Shell>();
    shell.set_machine(s.tailscale.me.host_name.as_str().into());
    shell.set_streaming(s.active || !s.guests.is_empty());
    overview(window, old, s);
    access(window, s);
    streaming(window, s);
    apps(window, s);
    network(window, old, s);
    system(window, s);
    account(window, s);
    let preferences = window.global::<ui::Preferences>();
    preferences.set_channel(s.slow.test_channel.into());
    preferences.set_language(words::language() as i32);
    preferences.set_scale(scale::scale() as i32);
    preferences.set_window_lock(s.slow.window_lock);
    shell.set_connected(true);
}

fn permission_rows(s: &Snapshot) -> Vec<Row> {
    let of = |key: &str, title: &str, yes: bool, granted: &str, missing: &str| Row {
        action: if yes { "" } else { tr!("Grant") }.into(),
        ..row(key, title, if yes { granted } else { missing }, if yes { Sign::Good } else { Sign::Attention })
    };
    let p = &s.permissions;
    let mut rows = vec![
        of("accessibility", tr!("Mouse and keyboard"), p.input, tr!("Clients can control this computer."), tr!("Clients can only watch until this is allowed.")),
        of("screen-recording", tr!("Screen"), p.screen, tr!("The screen can be captured."), tr!("Nothing can be shown until this is allowed.")),
    ];
    if let Some(granted) = p.firewall {
        rows.push(of("firewall", tr!("Firewall"), granted, tr!("Clients in your network get through."), tr!("It may keep clients out.")));
    }
    if let Some(granted) = p.virtual_display {
        // One can do without it.
        rows.push(Row { action: if granted { "" } else { tr!("Install") }.into(), ..row("virtual-display", tr!("Virtual display"), tr!("Clients can have a desktop of their own size, even without a monitor."), if granted { Sign::Good } else { Sign::Off }) });
    }
    if let Some(granted) = p.priority.filter(|_| cfg!(target_os = "linux")) {
        rows.push(of("priority", tr!("Priority"), granted, tr!("Streaming goes before other work."), tr!("Streaming may stutter while this computer is busy.")));
    }
    if let Some(done) = p.one_picture {
        let note = if done { tr!("KDE shows the screen as one picture, from the next login on.") } else { tr!("KDE may split the screen into layers. The stream can flicker while windows move.") };
        rows.push(Row { action: if done { "" } else { tr!("Turn off layers") }.into(), ..row("one-picture", tr!("Layers of the desktop"), note, if done { Sign::Good } else { Sign::Off }) });
    }
    if let Some(granted) = s.slow.direct_capture {
        rows.push(of("kms", tr!("Direct capture"), granted, tr!("The screen is read straight from the graphics card, the login screen included."), tr!("Shows the login screen, too, and never asks what to share.")));
    }
    if let Some(off) = s.slow.awdl_off {
        rows.push(Row {
            action: if off { tr!("Turn off") } else { tr!("Turn on") }.into(),
            on: off,
            ..row("awdl", tr!("Undisturbed Wi-Fi"), tr!("Keeps AirDrop and Handoff off while a client is connected, so the stream does not stutter."), if off { Sign::Good } else { Sign::Off })
        });
    }
    rows
}

/// Something the agent needs is not allowed yet.
pub(crate) fn needs_attention(s: &Snapshot) -> bool {
    permission_rows(s).iter().any(|r| r.sign == Sign::Attention)
}

fn overview(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
    let page = window.global::<ui::Overview>();
    if old.is_none_or(|o| o.link != s.link) {
        let code = qr(&s.link).filter(|_| !s.link.is_empty());
        page.set_pairable(code.is_some());
        page.set_code(code.unwrap_or_default());
    }
    let (lan, tailscale) = s.addresses();
    page.set_lan(lan.into());
    page.set_tailscale(tailscale.into());
    let browser = s.entitlement.active_backend == "rustshine" && s.entitlement.webrtc_enabled && !s.hostname.is_empty();
    page.set_web(if browser { format!("https://{}:{}", s.hostname, s.config.tls_port) } else { String::new() }.into());
    page.set_key(s.config.master_key.as_str().into());
    page.set_waiting(list(s.waiting.iter().map(|g| row(&g.share_id, g.name(), g.email.as_str(), Sign::Attention))));
    page.set_guests(list(s.guests.iter().map(|g| {
        let since = g.started_at.filter(|t| t.timestamp() > 0).map(|t| tr!("Since {}", when(t.timestamp()))).unwrap_or_default();
        Row { action: tr!("Disconnect").into(), ..row(&g.share_id, g.name(), since, Sign::Good) }
    })));
    let missing = permission_rows(s).iter().filter(|r| r.sign == Sign::Attention).count();
    let name = if s.streamer.is_empty() { tr!("No streamer") } else { &s.streamer };
    let work = &s.entitlement;
    let (streamer, sign) = match (s.running, work.download_in_progress) {
        (_, true) => (tr!("Downloading {}…", work.download_name), Sign::Attention),
        (true, _) if s.active => (tr!("{} is sending the screen to a client", name), Sign::Good),
        (true, _) => (tr!("{} waits for clients", name), Sign::Good),
        (false, _) => (tr!("{} is not running, so nobody can connect", name), Sign::Bad),
    };
    let tailnet = if s.tailscale.logged_in { (tr!("Reachable from anywhere"), Sign::Good) } else { (tr!("Not signed in: only the local network reaches this computer"), Sign::Off) };
    let permissions = match missing {
        0 => (tr!("Everything is allowed").into(), Sign::Good),
        1 => (tr!("1 permission is missing").into(), Sign::Attention),
        n => (tr!("{} permissions are missing", n), Sign::Attention),
    };
    let (sign_usb, _, usb) = usb(&s.usb);
    page.set_state(list([
        row("streaming", tr!("Streaming"), streamer, sign),
        row("network", tr!("Tailscale"), tailnet.0, tailnet.1),
        row("system", tr!("USB passthrough"), usb, sign_usb),
        row("system", tr!("Permissions"), permissions.0, permissions.1),
    ]));
}

fn access(window: &AgentWindow, s: &Snapshot) {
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

fn presets() -> [(Policy, &'static str); 4] {
    [(Policy::viewer(), tr!("View only")), (Policy::operator(), tr!("View and control")), (Policy::technician(), tr!("Everything")), (Policy::studio(), tr!("Film studio (TPN)"))]
}

/// The number of the ready-made set of rights, the last one for any other.
pub fn preset(policy: &Policy) -> usize {
    presets().iter().position(|(p, _)| p == policy).unwrap_or(presets().len())
}

pub(crate) fn preset_policy(index: usize) -> Option<Policy> {
    presets().into_iter().nth(index).map(|(p, _)| p)
}

fn describe(policy: &Policy) -> &'static str {
    presets().get(preset(policy)).map_or(tr!("Own choice of rights"), |(_, name)| name)
}

pub(crate) fn rights(window: &AgentWindow, policy: &Policy) {
    let page = window.global::<ui::Access>();
    let usb = &policy.usb;
    let kinds = [usb.allow_hid, usb.allow_pen_tablet, usb.allow_audio, usb.allow_mass_storage, usb.allow_other];
    let caps = RIGHTS.iter().map(|&(cap, title, note)| ui::Right { title: words::get(title).into(), note: words::get(note).into(), on: policy.caps.contains(cap) });
    let kinds = USB.iter().zip(kinds).map(|(&(title, note), on)| ui::Right { title: words::get(title).into(), note: words::get(note).into(), on });
    update(&page.get_rights(), caps.collect(), |rows| page.set_rights(rows));
    update(&page.get_usb(), kinds.collect(), |rows| page.set_usb(rows));
    page.set_preset(preset(policy) as i32);
}

/// Changes the rows in place, so that switches move and keep the focus.
fn update(rows: &ModelRc<ui::Right>, new: Vec<ui::Right>, replace: impl FnOnce(ModelRc<ui::Right>)) {
    if rows.row_count() != new.len() {
        return replace(list(new));
    }
    for (i, right) in new.into_iter().enumerate() {
        if rows.row_data(i).as_ref() != Some(&right) {
            rows.set_row_data(i, right);
        }
    }
}

pub(crate) fn set_right(policy: &mut Policy, index: usize, on: bool) {
    if let Some((cap, ..)) = RIGHTS.get(index) {
        policy.caps.set(*cap, on);
    }
}

pub(crate) fn set_usb(policy: &mut Policy, index: usize, on: bool) {
    let usb = &mut policy.usb;
    let kinds = [&mut usb.allow_hid, &mut usb.allow_pen_tablet, &mut usb.allow_audio, &mut usb.allow_mass_storage, &mut usb.allow_other];
    if let Some(kind) = kinds.into_iter().nth(index) {
        *kind = on;
    }
}

fn capture_name(mode: &str) -> SharedString {
    match mode {
        "" => tr!("Capture: automatic").into(),
        "kms" => tr!("Capture: {}", "KMS").into(),
        "kwin" => tr!("Capture: {}", "KWin").into(),
        "portal" => tr!("Capture: portal").into(),
        "x11" => tr!("Capture: {}", "X11").into(),
        other => tr!("Capture: {}", other).into(),
    }
}

fn streamers(s: &Snapshot) -> Vec<Streamer> {
    let e = &s.entitlement;
    let own_tag = plan(&e.tier);
    // Name, note, tag, version, offered, installed, busy, updatable.
    let of = |key: &str, name: &str, note: &str, tag: &str, version: &str, installed: bool, busy: bool, updatable: bool| {
        let capture = s.slow.captures.get(key);
        Streamer {
            key: key.into(),
            name: name.into(),
            note: note.into(),
            tag: tag.into(),
            version: version.into(),
            active: e.active_backend == key,
            installed,
            busy,
            updatable,
            test: s.slow.test_channels.get(key).copied().unwrap_or_default(),
            captures: list(capture.iter().flat_map(|c| &c.choices).map(|c| capture_name(c))),
            capture: capture.and_then(|c| c.choices.iter().position(|m| *m == c.mode)).map_or(-1, |i| i as i32),
        }
    };
    let mut rows = vec![
        of("rustshine", tr!("USBridge Streamer"), tr!("Has the web client, virtual displays and the login screen."), own_tag, &e.rustshine_version, e.rustshine_staged, e.rustshine_update_in_progress, e.rustshine_staged),
        of("sunshine", "Sunshine", tr!("The well-known open streamer. Works with Moonlight."), tr!("Open source"), &e.sunshine_version, e.active_backend == "sunshine" || !e.sunshine_version.is_empty() || !e.sunshine_updatable, e.sunshine_update_in_progress, e.sunshine_updatable),
    ];
    if e.vibepollo_available {
        rows.push(of("vibepollo", "Vibepollo", tr!("A Sunshine with virtual displays and frame pacing."), tr!("Open source"), &e.vibepollo_version, e.vibepollo_staged, e.vibepollo_update_in_progress, e.vibepollo_staged));
    }
    if e.rubylight_available {
        rows.push(of("rubylight", "Rubylight", tr!("A Sunshine made for Windows games."), tr!("Open source"), &e.rubylight_version, e.rubylight_staged, e.rubylight_update_in_progress, e.rubylight_staged));
    }
    if e.punktfunk_available {
        rows.push(of("punktfunk", "Punktfunk", tr!("Takes the picture from the desktop itself. Cannot show the login screen."), tr!("Open source"), &e.punktfunk_version, e.punktfunk_staged || e.active_backend == "punktfunk", e.punktfunk_update_in_progress, e.punktfunk_staged));
    }
    rows
}

fn streaming(window: &AgentWindow, s: &Snapshot) {
    let (page, e) = (window.global::<ui::Streaming>(), &s.entitlement);
    page.set_streamers(list(streamers(s)));
    page.set_work(if e.download_in_progress { tr!("Downloading {}…", e.download_name) } else { String::new() }.into());
    page.set_progress(100.0 * e.progress as f32);
    page.set_trouble(sentence(&e.last_error));
    page.set_update(e.rustshine_available_version.as_str().into());
    page.set_offered(e.rustshine_update_offer);
    page.set_own(e.active_backend == "rustshine");
    page.set_webrtc(e.webrtc_enabled);
    page.set_webtransport(e.webtransport_enabled);
    page.set_auto_update(s.slow.auto_update);
    page.set_gpus(list(s.slow.gpus.iter().map(|gpu| {
        let screens = if gpu.monitors.is_empty() { tr!("No displays").into() } else { gpu.monitors.join(", ") };
        Row { tag: if gpu.streaming { tr!("streaming") } else { "" }.into(), ..row("", gpu.name.as_str(), screens, if gpu.streaming { Sign::Good } else { Sign::Off }) }
    })));
    page.set_nvidia(s.slow.power_mode.is_some());
    page.set_power(POWER_MODES.iter().position(|m| Some(*m) == s.slow.power_mode.as_deref()).unwrap_or(0) as i32);
    page.set_two_pass(s.slow.two_pass);
}

fn sentence(text: &str) -> SharedString {
    crate::app::sentence(text).into()
}

fn apps(window: &AgentWindow, s: &Snapshot) {
    window.global::<ui::Apps>().set_rows(list(s.slow.apps.iter().enumerate().map(|(i, app)| {
        let command = [Some(&app.cmd), app.detached.first()].into_iter().flatten().find(|c| !c.is_empty());
        row(&i.to_string(), app.name.as_str(), command.map_or(tr!("Shows the desktop"), String::as_str), Sign::Off)
    })));
}

fn network(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
    let (page, config) = (window.global::<ui::Network>(), &s.config);
    let everywhere = matches!(config.listen_host.as_str(), "" | "0.0.0.0" | "::");
    page.set_address(if everywhere { tr!("Every network, port {}", config.http_port) } else { format!("{}:{}", config.listen_host, config.http_port) }.into());
    page.set_https(config.https());
    page.set_https_port(config.tls_port.to_string().into());
    page.set_streamer_port(config.sunshine_port.to_string().into());
    page.set_stream_address(s.slow.stream_host.as_str().into());
    page.set_web_page(if s.entitlement.active_backend == "sunshine" { format!("https://localhost:{}", config.sunshine_port) } else { String::new() }.into());
    page.set_web_user(s.slow.web_login.0.as_str().into());
    page.set_web_password(s.slow.web_login.1.as_str().into());
    // Not over what is being typed.
    if old.is_none_or(|o| o.config.tailscale_control_url != config.tailscale_control_url) {
        page.set_control_server(config.tailscale_control_url.as_str().into());
    }

    let c = &s.certificate;
    let until = c.expires_at.map(|t| tr!("Trusted by browsers, until {}", when(t.timestamp())));
    let (name, note, sign) = if c.trusted {
        (c.hostname.clone(), until.unwrap_or_default(), Sign::Good)
    } else if !c.tailnet_hostname.is_empty() {
        (c.tailnet_hostname.clone(), tr!("Trusted by browsers in your tailnet").into(), Sign::Good)
    } else if !c.last_error.is_empty() {
        (tr!("Not trusted by browsers").into(), crate::app::sentence(&c.last_error), Sign::Bad)
    } else if !s.account.logged_in && !c.device_names_off {
        (tr!("Not trusted by browsers").into(), tr!("Sign in to your USBridge account to get a free certificate.").into(), Sign::Attention)
    } else {
        (tr!("Not trusted by browsers").into(), tr!("On its way. This can take a minute after the first start.").into(), Sign::Attention)
    };
    page.set_certificate(sign);
    page.set_certificate_name(name.into());
    page.set_certificate_note(note.into());
    page.set_certificate_page(if c.tailnet_https_off { if c.tailnet_enable_url.is_empty() { "https://login.tailscale.com/admin/dns" } else { &c.tailnet_enable_url } } else { "" }.into());

    let t = &s.tailscale;
    page.set_tailscale(t.logged_in);
    page.set_tailscale_name(t.me.dns_name.trim_end_matches('.').into());
    page.set_tailscale_note(if t.logged_in { [&t.me.ip4, &t.me.user_login].into_iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" · ") } else { tr!("Sign in to reach this computer from anywhere.").into() }.into());
    page.set_peers(list(t.peers.iter().filter(|p| p.active).map(|p| {
        let way = if p.cur_addr.is_empty() { tr!("Through the relay {}", p.relay) } else { tr!("Directly, {}", p.cur_addr) };
        row("", p.host_name.as_str(), way, Sign::Good)
    })));
}

fn usb(usb: &Usb) -> (Sign, String, String) {
    if !usb.consent_given {
        return (Sign::Off, tr!("Off").into(), tr!("Off. Devices of the client stay with the client.").into());
    }
    if !usb.broker_alive {
        let why = [&usb.broker_last_exit, &usb.broker_error].into_iter().find(|e| !e.is_empty()).map_or_else(|| tr!("Starts again every 15 seconds.").to_owned(), |e| tr!("Starts again every 15 seconds. It says: {}", e));
        return (Sign::Bad, tr!("Not running").into(), why);
    }
    if !usb.vhci_driver && usb.dongle.is_none() {
        let note = if cfg!(target_os = "macos") { tr!("macOS takes devices only through the USBridge dongle. Plug one in.") } else { tr!("The USB driver is missing.") };
        return (Sign::Attention, tr!("Almost ready").into(), note.into());
    }
    let devices = match usb.sessions.len() {
        0 => tr!("No devices now.").into(),
        1 => tr!("1 device is connected.").into(),
        n => tr!("{} devices are connected.", n),
    };
    (Sign::Good, tr!("Ready").into(), devices)
}

fn system(window: &AgentWindow, s: &Snapshot) {
    let page = window.global::<ui::System>();
    page.set_permissions(list(permission_rows(s)));
    let (sign, title, note) = usb(&s.usb);
    page.set_usb(sign);
    page.set_usb_title(title.into());
    page.set_usb_note(note.into());
    let mut parts = Vec::new();
    if s.usb.consent_given {
        if !s.usb.vhci_driver && !cfg!(target_os = "macos") {
            parts.push(Row { action: tr!("Install").into(), ..row("driver", tr!("USB driver"), s.usb.driver_hint.as_str(), Sign::Attention) });
        }
        if cfg!(target_os = "linux") && !s.usb.attach_granted {
            parts.push(Row { action: tr!("Grant").into(), ..row("attach", tr!("Connecting devices"), tr!("Asks for the password each time until this is allowed once."), Sign::Attention) });
        }
        if let Some(dongle) = &s.usb.dongle {
            let good = dongle.error.is_empty();
            parts.push(row("", tr!("USBridge dongle"), if good { tr!("Firmware {}", dongle.firmware) } else { dongle.error.clone() }, if good { Sign::Good } else { Sign::Bad }));
        }
        if s.usb.broker_alive {
            let busy = s.usb.configured_port != 0 && s.usb.configured_port != s.usb.listen_port;
            let note = if busy { tr!("{}, as {} is taken", s.usb.listen_port, s.usb.configured_port) } else { s.usb.listen_port.to_string() };
            parts.push(row("", tr!("Port"), note, if busy { Sign::Attention } else { Sign::Good }));
        }
    }
    page.set_usb_parts(list(parts));
}

fn plan(tier: &str) -> &str {
    match tier {
        "pro" => "Pro",
        "enterprise" => "Enterprise",
        _ => tr!("Free"),
    }
}

fn account(window: &AgentWindow, s: &Snapshot) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_policy_is_known_by_its_preset() {
        assert_eq!(preset(&Policy::operator()), 1);
        let mut policy = Policy::operator();
        set_right(&mut policy, 4, true);
        assert_eq!((preset(&policy), describe(&policy)), (4, "Own choice of rights"));
        set_right(&mut policy, 4, false);
        assert_eq!(preset(&policy), 1);
        set_usb(&mut policy, 3, true);
        assert!(policy.usb.allow_mass_storage && preset(&policy) == 4);
    }

    #[test]
    fn a_missing_streamer_is_not_called_installed() {
        let mut s = Snapshot::default();
        s.entitlement.sunshine_updatable = true;
        s.entitlement.active_backend = "rustshine".into();
        let rows = streamers(&s);
        assert_eq!(rows.len(), 2, "only what this computer can run");
        assert!(rows[0].active && !rows[0].installed && !rows[1].installed);
    }

    #[test]
    fn usb_says_what_is_missing() {
        let mut state = Usb::default();
        assert_eq!(usb(&state).0, Sign::Off);
        state.consent_given = true;
        state.broker_last_exit = "port taken".into();
        assert!(usb(&state).2.contains("port taken"));
        state.broker_alive = true;
        assert_eq!(usb(&state).0, Sign::Attention);
        state.vhci_driver = true;
        state.sessions = vec!["1-1".into()];
        assert_eq!((usb(&state).0, usb(&state).2.as_str()), (Sign::Good, "1 device is connected."));
    }
}
