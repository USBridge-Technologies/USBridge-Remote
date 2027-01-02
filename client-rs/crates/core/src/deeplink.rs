//! `usbridge://` links: connect (from an agent's QR code), sync (the same from
//! a KVM) and join (a guest invitation).

use url::Url;

use crate::{connection::{Route, SavedConnection, is_tailnet_host}, invitation::is_share_id};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLink {
    Connect(ConnectLink),
    Join { share_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectLink {
    pub connection: SavedConnection,
    /// Connect without asking.
    pub immediate: bool,
    /// Seconds of benchmark to run once an immediate link streams.
    pub benchmark: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    // The link itself holds the master key, so errors never quote it.
    #[error("this is not a valid link")]
    Malformed,
    #[error("only usbridge:// links are supported")]
    Scheme,
    #[error("unknown link type, expected usbridge://connect or usbridge://join")]
    Action,
    #[error("the link has no host address")]
    MissingHost,
    #[error("the link has no access token")]
    MissingKey,
    #[error("the invitation link has no share id")]
    MissingShare,
}

pub fn parse(link: &str) -> Result<DeepLink, LinkError> {
    // From the mail of an invitation, which opens in a browser.
    if let Some((page, share_id)) = link.trim().split_once("#/join/")
        && (page.is_empty() || page.starts_with("https://"))
    {
        return if is_share_id(share_id) { Ok(DeepLink::Join { share_id: share_id.into() }) } else { Err(LinkError::MissingShare) };
    }
    let url = Url::parse(&link_of_code(link)).map_err(|_| LinkError::Malformed)?;
    if url.scheme() != "usbridge" {
        return Err(LinkError::Scheme);
    }
    let get = |name: &str| {
        url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.trim().to_owned()).filter(|v| !v.is_empty())
    };
    match url.host_str() {
        Some("join") => get("share").filter(|s| is_share_id(s)).map(|share_id| DeepLink::Join { share_id }).ok_or(LinkError::MissingShare),
        Some("connect" | "sync") => {
            let (mut lan, mut tailscale) = (get("internal_host"), get("tailscale_host"));
            if lan.is_none() && tailscale.is_none() {
                let host = get("host").ok_or(LinkError::MissingHost)?;
                let slot = if is_tailnet_host(&host) { &mut tailscale } else { &mut lan };
                *slot = Some(host);
            }
            let mut connection = SavedConnection {
                internal_host: lan.unwrap_or_default(),
                tailscale_host: tailscale.unwrap_or_default(),
                master_key: get("master_key").or_else(|| get("token")).or_else(|| get("secret")).ok_or(LinkError::MissingKey)?,
                route: Route::parse(&get("protocol").unwrap_or_default()),
                hw_id: get("hw_id").unwrap_or_default(),
                ..Default::default()
            };
            connection.normalize();
            Ok(DeepLink::Connect(ConnectLink {
                connection,
                immediate: get("immediate").as_deref() == Some("true"),
                benchmark: get("benchmark").and_then(|s| s.parse().ok()),
            }))
        }
        _ => Err(LinkError::Action),
    }
}

/// The link a QR code stands for. Older codes hold just `host:token`; anything
/// else is returned as it is.
pub fn link_of_code(code: &str) -> String {
    let code = code.trim();
    let old = if code.contains("://") { None } else { code.split_once(':') };
    let Some((host, token)) = old.filter(|(host, token)| !host.trim().is_empty() && !token.trim().is_empty()) else { return code.into() };
    let mut url = Url::parse("usbridge://connect").expect("constant URL");
    url.query_pairs_mut().append_pair("host", host.trim()).append_pair("master_key", token.trim());
    url.into()
}

/// The link that shares `connection`; contains its master key.
pub fn connect_link(connection: &SavedConnection) -> String {
    let mut url = Url::parse("usbridge://connect").expect("constant URL");
    let route = match connection.route {
        Route::Auto => "auto",
        Route::Tailscale => "tailscale",
        Route::Direct => "direct",
    };
    let pairs = [
        ("internal_host", connection.internal_host.as_str()),
        ("tailscale_host", &connection.tailscale_host),
        ("master_key", &connection.master_key),
        ("protocol", route),
        ("hw_id", &connection.hw_id),
    ];
    url.query_pairs_mut().extend_pairs(pairs.iter().filter(|(_, v)| !v.is_empty()));
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connect(link: &str) -> ConnectLink {
        match parse(link).unwrap() {
            DeepLink::Connect(c) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn old_single_host_links_are_classified() {
        let c = connect("usbridge://connect?host=100.70.0.1&token=k").connection;
        assert_eq!((c.tailscale_host.as_str(), c.internal_host.as_str(), c.master_key.as_str()), ("100.70.0.1", "", "k"));
    }

    #[test]
    fn immediate_benchmark_link() {
        let c = connect("usbridge://connect?host=10.0.0.1&master_key=k&immediate=true&benchmark=30");
        assert!(c.immediate);
        assert_eq!(c.benchmark, Some(30));
    }

    #[test]
    fn shared_link_round_trips_special_characters() {
        let original = SavedConnection {
            internal_host: "10.0.0.1:81".into(),
            host: "10.0.0.1:81".into(),
            master_key: "a+b/c=&d".into(),
            route: Route::Direct,
            ..Default::default()
        };
        assert_eq!(connect(&connect_link(&original)).connection, original);
    }

    #[test]
    fn rejects_bad_links_without_quoting_them() {
        for (link, error) in [
            ("nonsense", LinkError::Malformed),
            ("https://connect?host=a", LinkError::Scheme),
            ("usbridge://other", LinkError::Action),
            ("usbridge://connect?master_key=SECRET", LinkError::MissingHost),
            ("usbridge://connect?host=a", LinkError::MissingKey),
            ("usbridge://join", LinkError::MissingShare),
            ("usbridge://sync?host=a", LinkError::MissingKey),
        ] {
            assert_eq!(parse(link), Err(error));
        }
    }

    #[test]
    fn invitations_are_read_from_a_link_and_from_a_mail() {
        let share = "AbCdEfGhIjKlMnOpQrSt-_";
        for link in [format!("usbridge://join?share={share}"), format!("https://web.example/join.html#/join/{share}"), format!("#/join/{share}")] {
            assert_eq!(parse(&link), Ok(DeepLink::Join { share_id: share.into() }), "{link}");
        }
        for link in ["usbridge://join?share=s1", "https://web.example/join.html#/join/", "https://web.example/join.html#/join/../../../account"] {
            assert_eq!(parse(link), Err(LinkError::MissingShare), "{link}");
        }
    }

    #[test]
    fn links_of_a_kvm_and_older_codes_are_read() {
        for code in ["usbridge://sync?host=192.168.1.5&secret=a%2Bb&ver=2", " 192.168.1.5:a+b\n"] {
            let Ok(DeepLink::Connect(link)) = parse(code) else { panic!("{code}") };
            assert_eq!((link.connection.internal_host.as_str(), link.connection.master_key.as_str()), ("192.168.1.5", "a+b"));
        }
        for code in ["https://usbridge.io", "usbridge://connect?host=a&master_key=b", "hello", ":x"] {
            assert_eq!(link_of_code(code), code);
        }
    }
}
