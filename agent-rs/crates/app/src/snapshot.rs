//! Everything the window shows, read from the engine at once.

use std::collections::BTreeMap;

use usbridge_agent_admin::{Admin, Result, pairing_link, types::*};
use usbridge_core::{connection::SavedConnection, deeplink::{self, DeepLink}};

/// The streamers the agent knows, by the engine's names.
pub const STREAMERS: [&str; 5] = ["rustshine", "sunshine", "vibepollo", "rubylight", "punktfunk"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    pub config: Config,
    pub link: String,
    pub running: bool,
    pub active: bool,
    pub streamer: String,
    pub hostname: String,
    pub certificate: Certificate,
    pub entitlement: Entitlement,
    pub tailscale: Tailscale,
    pub usb: Usb,
    pub account: Account,
    pub waiting: Vec<Guest>,
    pub guests: Vec<Guest>,
    pub security: Security,
    pub permissions: Permissions,
    pub slow: Slow,
}

/// What changes only when somebody changes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Slow {
    pub shares: Vec<Share>,
    pub budget: Budget,
    pub moonlight: Vec<Moonlight>,
    pub apps: Vec<HostApp>,
    pub gpus: Vec<Gpu>,
    pub power_mode: Option<String>,
    pub two_pass: bool,
    pub auto_update: bool,
    pub test_channels: BTreeMap<String, bool>,
    pub captures: BTreeMap<String, Capture>,
    pub stream_host: String,
    pub web_login: (String, String),
    pub direct_capture: Option<bool>,
    pub awdl_off: Option<bool>,
    pub test_channel: bool,
    /// Remote clicks are kept out of this window.
    pub window_lock: bool,
}

/// What the engine cannot tell shows as empty; it logs why.
fn or_empty<T: Default>(result: Result<T>) -> T {
    result.unwrap_or_else(|error| {
        tracing::debug!(target: "agent", %error, "not known");
        T::default()
    })
}

/// The link for this machine. The engine makes it where it listens in every
/// network; else it is made here, of the one address there is.
async fn link(config: &Config) -> String {
    match config.listen_host.trim() {
        "" | "0.0.0.0" | "::" => pairing_link(config.http_port).await.unwrap_or_default(),
        host => link_to(host, config),
    }
}

/// Also if only this computer can use it: a client here needs it, too.
fn link_to(host: &str, config: &Config) -> String {
    if config.master_key.is_empty() {
        return String::new();
    }
    let host = if host.contains(':') { format!("[{host}]") } else { host.to_owned() };
    let host = if config.http_port == 8080 { host } else { format!("{host}:{}", config.http_port) };
    deeplink::connect_link(&SavedConnection { internal_host: host, master_key: config.master_key.clone(), ..Default::default() })
}

impl Slow {
    async fn read(admin: &Admin) -> Self {
        let (shares, budget, moonlight, apps, gpus, auto_update, stream_host, web_login) = tokio::join!(
            admin.shares(), admin.budget(), admin.moonlight_clients(), admin.apps(), admin.gpus(), admin.streamer_auto_update(), admin.stream_host(), admin.web_login(),
        );
        let (power_supported, power_mode, two_pass, awdl_off, test_channel, window_lock) = tokio::join!(admin.power_mode_supported(), admin.power_mode(), admin.two_pass(), admin.awdl_off(), admin.test_channel(), admin.window_locked());
        let mut slow = Self {
            shares: or_empty(shares),
            budget: or_empty(budget),
            moonlight: or_empty(moonlight),
            apps: or_empty(apps),
            gpus: or_empty(gpus),
            power_mode: or_empty(power_supported).then(|| or_empty(power_mode)),
            two_pass: or_empty(two_pass),
            auto_update: or_empty(auto_update),
            stream_host: or_empty(stream_host),
            web_login: or_empty(web_login),
            awdl_off: or_empty(awdl_off),
            test_channel: or_empty(test_channel),
            window_lock: or_empty(window_lock),
            ..Default::default()
        };
        for kind in STREAMERS {
            slow.test_channels.insert(kind.into(), or_empty(admin.streamer_test_channel(kind).await));
        }
        if cfg!(target_os = "linux") {
            slow.direct_capture = admin.direct_capture_granted().await.ok();
            for kind in ["sunshine", "vibepollo", "rubylight"] {
                slow.captures.insert(kind.into(), or_empty(admin.capture(kind).await));
            }
        }
        slow
    }
}

impl Snapshot {
    /// Fails only if there is no engine. Takes the slow part from `known`.
    pub async fn read(admin: &Admin, known: Option<Slow>) -> Result<Self> {
        let config = admin.config().await?;
        let slow = async {
            match known {
                Some(slow) => slow,
                None => Slow::read(admin).await,
            }
        };
        let (link, slow, running, active, streamer, hostname) = tokio::join!(link(&config), slow, admin.streamer_running(), admin.session_active(), admin.streamer_name(), admin.device_hostname());
        let (certificate, entitlement, tailscale, usb, account) = tokio::join!(admin.certificate(), admin.entitlement(), admin.tailscale(), admin.usb(), admin.account());
        let (waiting, guests, security, permissions) = tokio::join!(admin.guests_waiting(), admin.guests(), admin.security(), admin.permissions());
        // Whether to lock the window is not to be guessed.
        let (guests, security) = (guests?, security?);
        Ok(Self {
            link,
            slow,
            running: or_empty(running),
            active: or_empty(active),
            streamer: or_empty(streamer),
            hostname: or_empty(hostname),
            certificate: or_empty(certificate),
            entitlement: or_empty(entitlement),
            tailscale: or_empty(tailscale),
            usb: or_empty(usb),
            account: or_empty(account),
            waiting: or_empty(waiting),
            guests,
            security,
            permissions,
            config,
        })
    }

    /// The addresses in the link: in the local network and in the tailnet.
    pub fn addresses(&self) -> (String, String) {
        match deeplink::parse(&self.link) {
            Ok(DeepLink::Connect(link)) => (link.connection.internal_host, link.connection.tailscale_host),
            _ => Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_on_this_computer_gets_a_link() {
        let config = Config { http_port: 8180, master_key: "k".into(), ..Default::default() };
        let host = |host: &str| match deeplink::parse(&link_to(host, &config)) {
            Ok(DeepLink::Connect(link)) => (link.connection.internal_host, link.connection.master_key),
            other => panic!("{other:?}"),
        };
        assert_eq!(host("127.0.0.1"), ("127.0.0.1:8180".into(), "k".into()));
        assert_eq!(host("::1").0, "[::1]:8180");
        assert!(link_to("127.0.0.1", &Config::default()).is_empty(), "no key yet");
    }
}
