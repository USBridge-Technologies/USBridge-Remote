//! Saved connections.

use serde::{Deserialize, Deserializer, Serialize};

pub const FILE: &str = "connections.json";
pub const DEFAULT_PORT: u16 = 8080;

/// Which address a connection is dialled on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    /// LAN when there is a LAN address, Tailscale otherwise.
    #[default]
    Auto,
    Tailscale,
    Direct,
}

impl Route {
    pub fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "tailscale" => Self::Tailscale,
            "direct" => Self::Direct,
            _ => Self::Auto,
        }
    }
}

impl<'de> Deserialize<'de> for Route {
    /// Unknown routes from other client versions read as `Auto`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::parse(&String::deserialize(deserializer)?))
    }
}

/// Where a row lives: this device's file, or only the account's vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    #[default]
    Local,
    Cloud,
}

impl<'de> Deserialize<'de> for Origin {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let cloud = String::deserialize(deserializer)?.trim().eq_ignore_ascii_case("cloud");
        Ok(if cloud { Self::Cloud } else { Self::Local })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentKind {
    Software,
    Kvm,
}

impl AgentKind {
    /// Only an OS that names USBridge is the hardware.
    pub fn from_os(os: &str) -> Self {
        if os.to_ascii_lowercase().contains("usbridge") { Self::Kvm } else { Self::Software }
    }
}

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedConnection {
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub internal_host: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tailscale_host: String,
    /// Kept for the Go client, which matches rows by it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub host: String,
    pub master_key: String,
    #[serde(rename = "protocol")]
    pub route: Route,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tailscale_register: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_os: String,
    /// The agent's edition: opensource, free, pro, enterprise.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub remote_protocol: String,
    #[serde(skip_serializing_if = "is_local")]
    pub origin: Origin,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hw_id: String,
}

fn is_local(origin: &Origin) -> bool {
    *origin == Origin::Local
}

impl std::fmt::Debug for SavedConnection {
    /// The master key is a credential and must not reach a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedConnection")
            .field("name", &self.name)
            .field("internal_host", &self.internal_host)
            .field("tailscale_host", &self.tailscale_host)
            .field("route", &self.route)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

/// `*.ts.net`, or an address in Tailscale's 100.64.0.0/10.
pub fn is_tailnet_host(host: &str) -> bool {
    let bare = host_name(host).to_ascii_lowercase();
    match bare.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.octets()[0] == 100 && ip.octets()[1] & 0xC0 == 64,
        Err(_) => bare.ends_with(".ts.net"),
    }
}

/// `host[:port]` without the port. Bare IPv6 addresses are left whole.
pub fn host_name(host: &str) -> &str {
    split_host_port(host).0
}

pub fn split_host_port(host: &str) -> (&str, Option<u16>) {
    let host = host.trim();
    if let Some(rest) = host.strip_prefix('[')
        && let Some((inner, tail)) = rest.split_once(']')
    {
        return (inner, tail.strip_prefix(':').and_then(|p| p.parse().ok()));
    }
    match host.rsplit_once(':') {
        Some((name, port)) if !name.contains(':') => match port.parse() {
            Ok(port) if port != 0 => (name, Some(port)),
            _ => (host, None),
        },
        _ => (host, None),
    }
}

/// Splits pasted text such as `192.168.1.5 | 100.64.1.2` into (LAN, Tailscale).
pub fn split_hosts(raw: &str) -> (String, String) {
    let (mut lan, mut tailscale) = (String::new(), String::new());
    for part in raw.split(['|', ',', ';', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        let slot = if is_tailnet_host(part) { &mut tailscale } else { &mut lan };
        if slot.is_empty() {
            *slot = part.to_owned();
        }
    }
    (lan, tailscale)
}

impl SavedConnection {
    /// Trims fields and migrates rows that only have the old `host` field.
    pub fn normalize(&mut self) {
        for field in [&mut self.internal_host, &mut self.tailscale_host, &mut self.host, &mut self.master_key] {
            *field = field.trim().to_owned();
        }
        if self.internal_host.is_empty() && self.tailscale_host.is_empty() && !self.host.is_empty() {
            let slot = if is_tailnet_host(&self.host) { &mut self.tailscale_host } else { &mut self.internal_host };
            *slot = self.host.clone();
        }
        self.host = first_non_empty([&self.internal_host, &self.tailscale_host]).to_owned();
        if !self.tailscale_host.is_empty() {
            self.tailscale_register = false;
        }
    }

    /// The same saved machine on every device. The master key is stable while
    /// addresses differ, so it wins; rows without one match by address.
    pub fn sync_key(&self) -> String {
        match self.master_key.trim() {
            "" => {
                let host = first_non_empty([&self.host, &self.internal_host, &self.tailscale_host]);
                format!("h|{}", host.trim().to_lowercase())
            }
            key => format!("k|{key}"),
        }
    }

    /// What this computer keeps its own choices for the machine under: the
    /// address, which is no secret.
    pub fn place(&self) -> &str {
        first_non_empty([&self.internal_host, &self.tailscale_host, &self.host])
    }

    pub fn addresses(&self) -> impl Iterator<Item = String> {
        [&self.host, &self.internal_host, &self.tailscale_host]
            .into_iter()
            .map(|h| h.trim().to_lowercase())
            .filter(|h| !h.is_empty())
    }

    pub fn shares_address(&self, other: &Self) -> bool {
        self.addresses().any(|a| other.addresses().any(|b| a == b))
    }

    /// The route `Auto` stands for on this row.
    pub fn effective_route(&self) -> Route {
        match self.route {
            Route::Auto if self.internal_host.is_empty() && !self.tailscale_host.is_empty() => Route::Tailscale,
            Route::Auto => Route::Direct,
            chosen => chosen,
        }
    }

    /// The address to dial, `None` when the chosen route has none.
    pub fn dial_host(&self) -> Option<&str> {
        let host = match self.effective_route() {
            Route::Tailscale => &self.tailscale_host,
            _ => &self.internal_host,
        };
        (!host.is_empty()).then_some(host)
    }

    /// `None` until the machine was connected to and said what it is.
    pub fn kind(&self) -> Option<AgentKind> {
        (!self.remote_os.trim().is_empty()).then(|| AgentKind::from_os(&self.remote_os))
    }
}

pub(crate) fn first_non_empty<'a>(values: impl IntoIterator<Item = &'a String>) -> &'a str {
    values.into_iter().map(String::as_str).find(|v| !v.trim().is_empty()).unwrap_or_default()
}

/// Rows for this device's file: local, normalized, without exact repeats.
pub fn clean_loaded(rows: Vec<SavedConnection>) -> Vec<SavedConnection> {
    let mut out: Vec<SavedConnection> = Vec::with_capacity(rows.len());
    for mut row in rows.into_iter().filter(|r| r.origin == Origin::Local) {
        row.normalize();
        let same = |o: &SavedConnection| {
            o.sync_key() == row.sync_key()
                && o.internal_host.eq_ignore_ascii_case(&row.internal_host)
                && o.tailscale_host.eq_ignore_ascii_case(&row.tailscale_host)
        };
        if !out.iter().any(same) {
            out.push(row);
        }
    }
    out
}

/// "Connection N" with the first free number.
pub fn next_name(rows: &[SavedConnection]) -> String {
    (1..)
        .map(|n| format!("Connection {n}"))
        .find(|name| rows.iter().all(|r| r.name != *name))
        .expect("an unused number exists")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(lan: &str, ts: &str, key: &str) -> SavedConnection {
        SavedConnection { internal_host: lan.into(), tailscale_host: ts.into(), master_key: key.into(), ..Default::default() }
    }

    #[test]
    fn reads_go_files_and_unknown_values() {
        let json = r#"[{"name":"A","host":"100.70.1.2","master_key":" k ","protocol":"weird","origin":"local","future":1}]"#;
        let rows = clean_loaded(serde_json::from_str(json).unwrap());
        assert_eq!(rows[0].tailscale_host, "100.70.1.2");
        assert_eq!((rows[0].master_key.as_str(), rows[0].route), ("k", Route::Auto));
    }

    #[test]
    fn tailnet_detection_is_the_cgnat_range_only() {
        assert!(is_tailnet_host("100.104.80.51:8081"));
        assert!(is_tailnet_host("box.tail1.ts.net"));
        assert!(!is_tailnet_host("100.5.0.1"));
        assert!(!is_tailnet_host("192.168.1.2"));
    }

    #[test]
    fn host_port_forms() {
        assert_eq!(split_host_port("10.0.0.1:81"), ("10.0.0.1", Some(81)));
        assert_eq!(split_host_port("[::1]:81"), ("::1", Some(81)));
        assert_eq!(split_host_port("fe80::1"), ("fe80::1", None));
        assert_eq!(split_host_port("host"), ("host", None));
    }

    #[test]
    fn dialling_follows_the_route() {
        let mut c = row("10.0.0.1", "100.64.0.1", "k");
        assert_eq!(c.dial_host(), Some("10.0.0.1"));
        c.route = Route::Tailscale;
        assert_eq!(c.dial_host(), Some("100.64.0.1"));
        c.tailscale_host.clear();
        assert_eq!(c.dial_host(), None);
        assert_eq!(row("", "100.64.0.1", "k").dial_host(), Some("100.64.0.1"));
    }

    #[test]
    fn exact_repeats_collapse_but_two_addresses_of_one_agent_stay() {
        let rows = vec![row("a", "", "k"), row("a", "", "k"), row("b", "", "k")];
        assert_eq!(clean_loaded(rows).len(), 2);
    }

    #[test]
    fn cloud_rows_are_not_loaded_from_disk() {
        let mut c = row("a", "", "k");
        c.origin = Origin::Cloud;
        assert!(clean_loaded(vec![c]).is_empty());
    }

    #[test]
    fn debug_hides_the_master_key() {
        assert!(!format!("{:?}", row("a", "", "TOPSECRET")).contains("TOPSECRET"));
    }

    #[test]
    fn pasted_hosts_and_names() {
        assert_eq!(split_hosts("192.168.1.5 | 100.64.1.2"), ("192.168.1.5".into(), "100.64.1.2".into()));
        let named = SavedConnection { name: "Connection 1".into(), ..Default::default() };
        assert_eq!(next_name(&[named]), "Connection 2");
    }
}
