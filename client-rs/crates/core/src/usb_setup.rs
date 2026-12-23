//! Setting up a KVM over its USB cable.
//!
//! A KVM adds a network adapter to the computer it is plugged into and is
//! 10.55.0.1 there. Within 30 minutes of powering on it hands its access
//! token to the first one asking, once.

use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use reqwest::StatusCode;
use serde::Deserialize;
use tokio::time::{Instant, sleep};

use crate::api::AgentClient;

const KVM: &str = "http://10.55.0.1";
const SETUP_NETWORK: &str = "10.55.0.";
const TIMEOUT: Duration = Duration::from_secs(5);
/// Its adapter and its server come up a few seconds apart after power on.
const RETRY_FOR: Duration = Duration::from_secs(25);
const RETRY_EVERY: Duration = Duration::from_millis(1500);
const FOLLOW_FOR: Duration = Duration::from_secs(5 * 60);
const FOLLOW_EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Claim {
    pub master_key: String,
    pub host: String,
    pub lan_addrs: Option<Vec<String>>,
    pub hostname: String,
}

impl Claim {
    /// The KVM has no address in the local network yet, so `host` works only
    /// while the cable is in.
    pub fn is_temporary(&self) -> bool {
        self.lan_addrs.as_ref().is_none_or(Vec::is_empty)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SetupError {
    #[error("Connect the KVM's USB cable to this computer and wait a few seconds after it powers on. A KVM that is already set up does not offer this: add it with its address and token.")]
    NotFound,
    #[error("The KVM refused: it hands its token only to the computer its USB cable is plugged into.")]
    Forbidden,
    #[error("The KVM hands out its token only for 30 minutes after it powers on. Power it off and on, then try again.")]
    WindowClosed,
    #[error("This KVM was already set up{}. If that was not you, reset it to factory settings.", .0.map(|at| format!(" on {}", at.with_timezone(&Local).format("%Y-%m-%d %H:%M"))).unwrap_or_default())]
    Claimed(Option<DateTime<Utc>>),
    #[error("The KVM gave an answer this version does not know (HTTP {0}).")]
    Unknown(u16),
}

impl SetupError {
    /// The KVM may just not be up yet.
    fn may_pass(&self) -> bool {
        matches!(self, Self::NotFound | Self::Forbidden | Self::Unknown(_))
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Refusal {
    error: String,
    claimed_at: Option<DateTime<Utc>>,
}

async fn ask(kvm: &str) -> Result<Claim, SetupError> {
    // A client of its own each time: a pooled connection from before the
    // adapter had its address would go on failing.
    let http = reqwest::Client::builder().timeout(TIMEOUT).no_proxy().build().expect("TLS provider is installed");
    // The KVM has no clock until it is online, and takes ours.
    let url = format!("{kvm}/api/setup/claim?t={}", Utc::now().timestamp());
    let answer = http.get(url).send().await.map_err(|_| SetupError::NotFound)?;
    let status = answer.status();
    if status == StatusCode::FORBIDDEN {
        return Err(SetupError::Forbidden);
    }
    let body = answer.bytes().await.map_err(|_| SetupError::NotFound)?;
    if status == StatusCode::OK
        && let Ok(claim) = serde_json::from_slice::<Claim>(&body)
        && !claim.master_key.is_empty()
        && !claim.host.is_empty()
    {
        return Ok(claim);
    }
    let refusal: Refusal = serde_json::from_slice(&body).unwrap_or_default();
    Err(match refusal.error.as_str() {
        "claimed" => SetupError::Claimed(refusal.claimed_at),
        "window_closed" => SetupError::WindowClosed,
        _ => SetupError::Unknown(status.as_u16()),
    })
}

async fn claim_from(kvm: &str, retry_for: Duration, every: Duration) -> Result<Claim, SetupError> {
    let end = Instant::now() + retry_for;
    loop {
        match ask(kvm).await {
            Err(error) if error.may_pass() && Instant::now() + every < end => sleep(every).await,
            result => return result,
        }
    }
}

/// Asks the KVM on the USB cable for its token, for a while if it does not
/// answer. The answer comes only once: keep it.
pub async fn claim() -> Result<Claim, SetupError> {
    claim_from(KVM, RETRY_FOR, RETRY_EVERY).await
}

/// The address the KVM gets in the local network, if it does within minutes.
pub async fn network_address(claim: &Claim) -> Option<String> {
    let agent = AgentClient::new(&claim.host, &claim.master_key);
    let end = Instant::now() + FOLLOW_FOR;
    while Instant::now() < end {
        if let Ok(network) = agent.network().await {
            let ethernet = network.ethernet;
            if ethernet.connected && !ethernet.ip.is_empty() && !ethernet.ip.starts_with(SETUP_NETWORK) {
                return Some(ethernet.ip);
            }
        }
        sleep(FOLLOW_EVERY).await;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use serde_json::json;

    use super::*;
    use crate::testing::{Reply, serve};

    const SOON: Duration = Duration::from_millis(5);

    #[tokio::test]
    async fn waits_for_a_kvm_that_is_starting() {
        let asked = AtomicU32::new(0);
        let kvm = serve(move |request| {
            assert!(request.path.starts_with("/api/setup/claim?t="));
            match asked.fetch_add(1, Ordering::Relaxed) {
                0 => Reply::text(403, "forbidden"),
                1 => Reply::text(502, "starting"),
                _ => Reply::json(200, json!({ "master_key": "key", "host": "10.55.0.1", "lan_addrs": null, "hostname": "kvm" })),
            }
        })
        .await;
        let claim = claim_from(&kvm, Duration::from_secs(5), SOON).await.unwrap_or_default();
        assert_eq!((claim.master_key.as_str(), claim.hostname.as_str()), ("key", "kvm"));
        assert!(claim.is_temporary());
    }

    #[tokio::test]
    async fn a_refusal_is_final() {
        let asked = std::sync::Arc::new(AtomicU32::new(0));
        let count = asked.clone();
        let kvm = serve(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            Reply::json(409, json!({ "error": "claimed", "claimed_at": "2026-12-23T10:00:00Z" }))
        })
        .await;
        let error = claim_from(&kvm, Duration::from_secs(5), SOON).await.err().unwrap();
        assert!(matches!(error, SetupError::Claimed(Some(_))) && error.to_string().contains("2026-12-23"));
        assert_eq!(asked.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn gives_up_when_nothing_answers() {
        crate::init_tls();
        let result = claim_from("http://127.0.0.1:1", Duration::ZERO, SOON).await;
        assert_eq!(result.err(), Some(SetupError::NotFound));
    }
}
