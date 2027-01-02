//! The first page.

use slint::ComponentHandle;

use super::{parts::{list, qr, row, when}, system::usb};
use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Row, Sign}, words::tr};

pub(super) fn permission_rows(s: &Snapshot) -> Vec<Row> {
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

pub(super) fn overview(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
    let page = window.global::<ui::Overview>();
    if old.is_none_or(|o| o.link != s.link) {
        let code = qr(&s.link).filter(|_| !s.link.is_empty());
        page.set_pairable(code.is_some());
        page.set_code(code.unwrap_or_default());
    }
    let (lan, tailscale) = s.addresses();
    page.set_lan(lan.into());
    page.set_tailscale(tailscale.into());
    let browser = s.entitlement.active_backend == "rustshine" && s.entitlement.webrtc_enabled && !s.certificate.tailnet_hostname.is_empty();
    page.set_web(if browser { format!("https://{}:{}", s.certificate.tailnet_hostname, s.config.tls_port) } else { String::new() }.into());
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
