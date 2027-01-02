//! Addresses, Tailscale and the certificate.

use slint::ComponentHandle;

use super::parts::{list, row};
use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Sign}, words::tr};

pub(super) fn network(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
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
    let (name, note, sign) = if c.tailnet_hostname.is_empty() {
        (tr!("Not trusted by browsers").into(), tr!("This computer uses a certificate of its own. Browsers ask once whether to accept it."), Sign::Attention)
    } else {
        (c.tailnet_hostname.clone(), tr!("Trusted by browsers in your tailnet"), Sign::Good)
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
