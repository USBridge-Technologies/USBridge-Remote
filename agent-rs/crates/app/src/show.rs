//! Puts a snapshot on the screens.

use std::rc::Rc;

use chrono::{DateTime, Local, Utc};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, VecModel};
use usbridge_agent_admin::types::*;

use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Row, Shell, Sign, Streamer}};

pub const POWER_MODES: [&str; 5] = ["max", "consistent", "adaptive", "optimal", "driver"];
const RIGHTS: [(Caps, &str, &str); 14] = [
    (Caps::VIEW, "See the screen", ""),
    (Caps::AUDIO, "Hear the sound", ""),
    (Caps::INPUT, "Mouse and keyboard", ""),
    (Caps::PEN, "Pen tablet", ""),
    (Caps::GAMEPAD, "Gamepads", ""),
    (Caps::CLIPBOARD_IN, "Paste into this computer", ""),
    (Caps::CLIPBOARD_OUT, "Copy out of this computer", ""),
    (Caps::FILES, "Transfer files", ""),
    (Caps::USB, "USB devices", "Of the kinds chosen below"),
    (Caps::DISKS, "Disks and disk images", ""),
    (Caps::DISPLAY, "Virtual displays", ""),
    (Caps::VIDEO_SETTINGS, "Video settings", ""),
    (Caps::DISPLAY_MAIN, "Choose the main display", ""),
    (Caps::DISPLAY_EXCLUSIVE, "Turn the other displays off", ""),
];
const USB: [(&str, &str); 5] = [
    ("Mice, keyboards and 3D mice", ""),
    ("Pen tablets", ""),
    ("Sound", ""),
    ("Flash drives and disks", ""),
    ("Everything else", "Such as license dongles and adapters"),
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
    shell.set_trouble(format!("{why} This window opens by itself once it runs.").into());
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
    preferences.set_window_lock(s.slow.window_lock);
    shell.set_connected(true);
}

fn permission_rows(s: &Snapshot) -> Vec<Row> {
    let of = |key: &str, title: &str, yes: bool, granted: &str, missing: &str| Row {
        action: if yes { "" } else { "Grant" }.into(),
        ..row(key, title, if yes { granted } else { missing }, if yes { Sign::Good } else { Sign::Attention })
    };
    let p = &s.permissions;
    let mut rows = vec![
        of("accessibility", "Mouse and keyboard", p.input, "Clients can control this computer.", "Clients can only watch until this is allowed."),
        of("screen-recording", "Screen", p.screen, "The screen can be captured.", "Nothing can be shown until this is allowed."),
    ];
    if let Some(granted) = p.firewall {
        rows.push(of("firewall", "Firewall", granted, "Clients in your network get through.", "It may keep clients out."));
    }
    if let Some(granted) = p.virtual_display {
        // One can do without it.
        rows.push(Row { action: if granted { "" } else { "Install" }.into(), ..row("virtual-display", "Virtual display", "Clients can have a desktop of their own size, even without a monitor.", if granted { Sign::Good } else { Sign::Off }) });
    }
    if let Some(granted) = p.priority.filter(|_| cfg!(target_os = "linux")) {
        rows.push(of("priority", "Priority", granted, "Streaming goes before other work.", "Streaming may stutter while this computer is busy."));
    }
    if let Some(done) = p.one_picture {
        let note = if done { "KDE shows the screen as one picture, from the next login on." } else { "KDE may split the screen into layers. The stream can flicker while windows move." };
        rows.push(Row { action: if done { "" } else { "Turn off layers" }.into(), ..row("one-picture", "Layers of the desktop", note, if done { Sign::Good } else { Sign::Off }) });
    }
    if let Some(granted) = s.slow.direct_capture {
        rows.push(of("kms", "Direct capture", granted, "The screen is read straight from the graphics card, the login screen included.", "Shows the login screen, too, and never asks what to share."));
    }
    if let Some(off) = s.slow.awdl_off {
        rows.push(Row {
            action: if off { "Turn off" } else { "Turn on" }.into(),
            on: off,
            ..row("awdl", "Undisturbed Wi-Fi", "Keeps AirDrop and Handoff off while a client is connected, so the stream does not stutter.", if off { Sign::Good } else { Sign::Off })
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
        let since = g.started_at.filter(|t| t.timestamp() > 0).map(|t| format!("Since {}", when(t.timestamp()))).unwrap_or_default();
        Row { action: "Disconnect".into(), ..row(&g.share_id, g.name(), since, Sign::Good) }
    })));
    let missing = permission_rows(s).iter().filter(|r| r.sign == Sign::Attention).count();
    let name = if s.streamer.is_empty() { "No streamer" } else { &s.streamer };
    let work = &s.entitlement;
    let (streamer, sign) = match (s.running, work.download_in_progress) {
        (_, true) => (format!("Downloading {}…", work.download_name), Sign::Attention),
        (true, _) if s.active => (format!("{name} is sending the screen to a client"), Sign::Good),
        (true, _) => (format!("{name} waits for clients"), Sign::Good),
        (false, _) => (format!("{name} is not running, so nobody can connect"), Sign::Bad),
    };
    let tailnet = if s.tailscale.logged_in { ("Reachable from anywhere", Sign::Good) } else { ("Not signed in: only the local network reaches this computer", Sign::Off) };
    let permissions = match missing {
        0 => ("Everything is allowed".into(), Sign::Good),
        1 => ("1 permission is missing".into(), Sign::Attention),
        n => (format!("{n} permissions are missing"), Sign::Attention),
    };
    let (sign_usb, _, usb) = usb(&s.usb);
    page.set_state(list([
        row("streaming", "Streaming", streamer, sign),
        row("network", "Tailscale", tailnet.0, tailnet.1),
        row("system", "USB passthrough", usb, sign_usb),
        row("system", "Permissions", permissions.0, permissions.1),
    ]));
}

fn access(window: &AgentWindow, s: &Snapshot) {
    let page = window.global::<ui::Access>();
    let now = Utc::now().timestamp();
    page.set_shares(list(s.slow.shares.iter().map(|share| {
        let (tag, sign) = match (share.revoked_at != 0, share.expired(now)) {
            (true, _) => ("Revoked", Sign::Off),
            (_, true) => ("Ended", Sign::Off),
            _ if s.guests.iter().any(|g| g.share_id == share.id) => ("Connected", Sign::Good),
            _ => ("Active", Sign::Good),
        };
        let mut note = vec![describe(&share.rights()).to_owned()];
        if share.live(now) && share.expires_at != 0 {
            note.push(format!("until {}", when(share.expires_at)));
        }
        note.push(if share.last_seen_at == 0 { "not used yet".into() } else { format!("last used {}", when(share.last_seen_at)) });
        Row { tag: tag.into(), on: share.live(now) && share.token().is_some(), ..row(&share.id, share.name(), note.join(" · "), sign) }
    })));
    let budget = &s.slow.budget;
    page.set_full(budget.limit > 0 && budget.used >= budget.limit);
    page.set_budget(if budget.limit == 0 { String::new() } else { format!("{} of {} in use{}.", budget.used, budget.limit, if budget.paid { "" } else { "; Pro allows more" }) }.into());
    page.set_moonlight(list(s.slow.moonlight.iter().map(|c| row(&c.uuid, if c.name.is_empty() { &c.uuid } else { &c.name }.as_str(), "", Sign::Good))));
    page.set_always_ask(s.security.always_require);
    page.set_master_off(s.security.disable_master_remote);
}

fn presets() -> [(Policy, &'static str); 4] {
    [(Policy::viewer(), "View only"), (Policy::operator(), "View and control"), (Policy::technician(), "Everything"), (Policy::studio(), "Film studio (TPN)")]
}

/// The number of the ready-made set of rights, the last one for any other.
pub fn preset(policy: &Policy) -> usize {
    presets().iter().position(|(p, _)| p == policy).unwrap_or(presets().len())
}

pub(crate) fn preset_policy(index: usize) -> Option<Policy> {
    presets().into_iter().nth(index).map(|(p, _)| p)
}

fn describe(policy: &Policy) -> &'static str {
    presets().get(preset(policy)).map_or("Own choice of rights", |(_, name)| name)
}

pub(crate) fn rights(window: &AgentWindow, policy: &Policy) {
    let page = window.global::<ui::Access>();
    let usb = &policy.usb;
    let kinds = [usb.allow_hid, usb.allow_pen_tablet, usb.allow_audio, usb.allow_mass_storage, usb.allow_other];
    let caps = RIGHTS.iter().map(|&(cap, title, note)| ui::Right { title: title.into(), note: note.into(), on: policy.caps.contains(cap) });
    let kinds = USB.iter().zip(kinds).map(|(&(title, note), on)| ui::Right { title: title.into(), note: note.into(), on });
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
        "" => "Capture: automatic".into(),
        "kms" => "Capture: KMS".into(),
        "kwin" => "Capture: KWin".into(),
        "portal" => "Capture: portal".into(),
        "x11" => "Capture: X11".into(),
        other => format!("Capture: {other}").into(),
    }
}

fn streamers(s: &Snapshot) -> Vec<Streamer> {
    let e = &s.entitlement;
    let own_tag = match e.tier.as_str() {
        "pro" => "Pro",
        "enterprise" => "Enterprise",
        _ => "Free",
    };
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
        of("rustshine", "USBridge Streamer", "Has the web client, virtual displays and the login screen.", own_tag, &e.rustshine_version, e.rustshine_staged, e.rustshine_update_in_progress, e.rustshine_staged),
        of("sunshine", "Sunshine", "The well-known open streamer. Works with Moonlight.", "Open source", &e.sunshine_version, e.active_backend == "sunshine" || !e.sunshine_version.is_empty() || !e.sunshine_updatable, e.sunshine_update_in_progress, e.sunshine_updatable),
    ];
    if e.vibepollo_available {
        rows.push(of("vibepollo", "Vibepollo", "A Sunshine with virtual displays and frame pacing.", "Open source", &e.vibepollo_version, e.vibepollo_staged, e.vibepollo_update_in_progress, e.vibepollo_staged));
    }
    if e.rubylight_available {
        rows.push(of("rubylight", "Rubylight", "A Sunshine made for Windows games.", "Open source", &e.rubylight_version, e.rubylight_staged, e.rubylight_update_in_progress, e.rubylight_staged));
    }
    if e.punktfunk_available {
        rows.push(of("punktfunk", "Punktfunk", "Takes the picture from the desktop itself. Cannot show the login screen.", "Open source", &e.punktfunk_version, e.punktfunk_staged || e.active_backend == "punktfunk", e.punktfunk_update_in_progress, e.punktfunk_staged));
    }
    rows
}

fn streaming(window: &AgentWindow, s: &Snapshot) {
    let (page, e) = (window.global::<ui::Streaming>(), &s.entitlement);
    page.set_streamers(list(streamers(s)));
    page.set_work(if e.download_in_progress { format!("Downloading {}…", e.download_name) } else { String::new() }.into());
    page.set_progress(100.0 * e.progress as f32);
    page.set_trouble(sentence(&e.last_error));
    page.set_update(e.rustshine_available_version.as_str().into());
    page.set_offered(e.rustshine_update_offer);
    page.set_own(e.active_backend == "rustshine");
    page.set_webrtc(e.webrtc_enabled);
    page.set_webtransport(e.webtransport_enabled);
    page.set_auto_update(s.slow.auto_update);
    page.set_gpus(list(s.slow.gpus.iter().map(|gpu| {
        let screens = if gpu.monitors.is_empty() { "No displays".into() } else { gpu.monitors.join(", ") };
        Row { tag: if gpu.streaming { "streaming" } else { "" }.into(), ..row("", gpu.name.as_str(), screens, if gpu.streaming { Sign::Good } else { Sign::Off }) }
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
        row(&i.to_string(), app.name.as_str(), command.map_or("Shows the desktop", String::as_str), Sign::Off)
    })));
}

fn network(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
    let (page, config) = (window.global::<ui::Network>(), &s.config);
    let everywhere = matches!(config.listen_host.as_str(), "" | "0.0.0.0" | "::");
    page.set_address(if everywhere { format!("Every network, port {}", config.http_port) } else { format!("{}:{}", config.listen_host, config.http_port) }.into());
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
    let until = c.expires_at.map(|t| format!("Trusted by browsers, until {}", when(t.timestamp())));
    let (name, note, sign) = if c.trusted {
        (c.hostname.clone(), until.unwrap_or_default(), Sign::Good)
    } else if !c.tailnet_hostname.is_empty() {
        (c.tailnet_hostname.clone(), "Trusted by browsers in your tailnet".into(), Sign::Good)
    } else if !c.last_error.is_empty() {
        ("Not trusted by browsers".into(), crate::app::sentence(&c.last_error), Sign::Bad)
    } else if !s.account.logged_in && !c.device_names_off {
        ("Not trusted by browsers".into(), "Sign in to your USBridge account to get a free certificate.".into(), Sign::Attention)
    } else {
        ("Not trusted by browsers".into(), "On its way. This can take a minute after the first start.".into(), Sign::Attention)
    };
    page.set_certificate(sign);
    page.set_certificate_name(name.into());
    page.set_certificate_note(note.into());
    page.set_certificate_page(if c.tailnet_https_off { if c.tailnet_enable_url.is_empty() { "https://login.tailscale.com/admin/dns" } else { &c.tailnet_enable_url } } else { "" }.into());

    let t = &s.tailscale;
    page.set_tailscale(t.logged_in);
    page.set_tailscale_name(t.me.dns_name.trim_end_matches('.').into());
    page.set_tailscale_note(if t.logged_in { [&t.me.ip4, &t.me.user_login].into_iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" · ") } else { "Sign in to reach this computer from anywhere.".into() }.into());
    page.set_peers(list(t.peers.iter().filter(|p| p.active).map(|p| {
        let way = if p.cur_addr.is_empty() { format!("Through the relay {}", p.relay) } else { format!("Directly, {}", p.cur_addr) };
        row("", p.host_name.as_str(), way, Sign::Good)
    })));
}

fn usb(usb: &Usb) -> (Sign, String, String) {
    if !usb.consent_given {
        return (Sign::Off, "Off".into(), "Off. Devices of the client stay with the client.".into());
    }
    if !usb.broker_alive {
        let why = [&usb.broker_last_exit, &usb.broker_error].into_iter().find(|e| !e.is_empty()).map(|e| format!(" It says: {e}")).unwrap_or_default();
        return (Sign::Bad, "Not running".into(), format!("Starts again every 15 seconds.{why}"));
    }
    if !usb.vhci_driver && usb.dongle.is_none() {
        let note = if cfg!(target_os = "macos") { "macOS takes devices only through the USBridge dongle. Plug one in." } else { "The USB driver is missing." };
        return (Sign::Attention, "Almost ready".into(), note.into());
    }
    let devices = match usb.sessions.len() {
        0 => "No devices now.".into(),
        1 => "1 device is connected.".into(),
        n => format!("{n} devices are connected."),
    };
    (Sign::Good, "Ready".into(), devices)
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
            parts.push(Row { action: "Install".into(), ..row("driver", "USB driver", s.usb.driver_hint.as_str(), Sign::Attention) });
        }
        if cfg!(target_os = "linux") && !s.usb.attach_granted {
            parts.push(Row { action: "Grant".into(), ..row("attach", "Connecting devices", "Asks for the password each time until this is allowed once.", Sign::Attention) });
        }
        if let Some(dongle) = &s.usb.dongle {
            let good = dongle.error.is_empty();
            parts.push(row("", "USBridge dongle", if good { format!("Firmware {}", dongle.firmware) } else { dongle.error.clone() }, if good { Sign::Good } else { Sign::Bad }));
        }
        if s.usb.broker_alive {
            let busy = s.usb.configured_port != 0 && s.usb.configured_port != s.usb.listen_port;
            let note = if busy { format!("{}, as {} is taken", s.usb.listen_port, s.usb.configured_port) } else { s.usb.listen_port.to_string() };
            parts.push(row("", "Port", note, if busy { Sign::Attention } else { Sign::Good }));
        }
    }
    page.set_usb_parts(list(parts));
}

fn plan(tier: &str) -> &str {
    match tier {
        "pro" => "Pro",
        "enterprise" => "Enterprise",
        _ => "Free",
    }
}

fn account(window: &AgentWindow, s: &Snapshot) {
    let (page, a, e) = (window.global::<ui::Account>(), &s.account, &s.entitlement);
    page.set_email(if a.logged_in { a.email.as_str() } else { "" }.into());
    page.set_initial(a.email.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into());
    page.set_signing_in(a.login_in_progress);
    page.set_trouble(sentence(&a.last_error));
    let free = plan(&e.tier) == "Free";
    page.set_free(free);
    page.set_paying(e.link_in_progress);
    page.set_plan(plan(&e.tier).into());
    let until = e.expires_at.map(|t| format!(" Checked again by {}.", when(t.timestamp()))).unwrap_or_default();
    page.set_plan_note(if e.link_in_progress { "Waiting for the payment in your browser…".into() } else if free { "Everything works. Pro adds full colour (4:4:4) and pen tablets.".into() } else { format!("Full colour (4:4:4) and pen tablets are on.{until}") }.into());
    page.set_licenses(list(a.licenses.iter().map(|l| {
        let state = match l.status.as_str() {
            "licensed" => "Active",
            "trial" => "Trial",
            "trial_used" => "Trial ended",
            "revoked" => "Revoked",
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
