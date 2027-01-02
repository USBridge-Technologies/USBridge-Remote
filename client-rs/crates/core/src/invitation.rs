//! The guest's side of an invitation (`docs/GUEST_ACCESS.md`): who signs in
//! with the address it went to gets tickets for the machine, each good for a
//! few minutes and only together with a key that never leaves this client.

use std::{sync::{Arc, Mutex, MutexGuard, PoisonError, Weak}, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use usbridge_rt::{Instant, sleep};

use crate::{account::Account, sync::cloud::{CloudError, Share, Ticket}};

/// A ticket is replaced this long before it ends.
const AHEAD: Duration = Duration::from_secs(150);
const AGAIN: Duration = Duration::from_secs(15);

#[derive(Debug, thiserror::Error)]
pub enum JoinError {
    #[error("Sign in with the e-mail address that received the invitation.")]
    SignIn,
    #[error("This account is not the one that was invited. Sign in with the e-mail address that received the invitation.")]
    NotInvited,
    #[error("This access has ended. Ask for a new invitation.")]
    Ended,
    #[error("Too many attempts. Try again later.")]
    TooOften,
    #[error("The invitation could not be opened: {0}")]
    Other(String),
}

impl From<CloudError> for JoinError {
    fn from(error: CloudError) -> Self {
        match error {
            CloudError::Unauthorized => Self::SignIn,
            CloudError::NotFound => Self::NotInvited,
            CloudError::Gone => Self::Ended,
            CloudError::TooOften => Self::TooOften,
            error => Self::Other(error.to_string()),
        }
    }
}

/// As the agent makes them: 128 random bits and more.
pub fn is_share_id(id: &str) -> bool {
    (22..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What the role lets a guest do, for people.
pub fn rights(role: &str) -> &'static str {
    match role {
        "viewer" => "You can see the screen and hear the sound.",
        "operator" => "You can see the screen and use the keyboard, the mouse and the clipboard.",
        "technician" => "You can control the computer and use its devices.",
        _ => "You can do what the owner has chosen for you.",
    }
}

struct Now {
    ticket: Ticket,
    until: Instant,
}

/// A way into one machine, for as long as this is kept.
pub struct Guest {
    share: String,
    key: SigningKey,
    now: Mutex<Now>,
}

impl Guest {
    /// Asks the account service for the first ticket. Others follow by
    /// themselves.
    pub async fn join(account: &Arc<Account>, share: &str) -> Result<Arc<Self>, JoinError> {
        if !is_share_id(share) {
            return Err(JoinError::Other("the link is not complete".into()));
        }
        let key = SigningKey::random(&mut rand::rngs::OsRng);
        let ticket = ask(account, share, &key).await?;
        let guest = Arc::new(Self { share: share.to_owned(), key, now: Mutex::new(Now::of(ticket)) });
        usbridge_rt::spawn(keep_fresh(Arc::downgrade(&guest), account.clone()));
        Ok(guest)
    }

    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Of the machine.
    pub fn hw_id(&self) -> String {
        self.now().ticket.hw_id.clone()
    }

    pub fn device_name(&self) -> String {
        Some(self.now().ticket.device_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Shared computer".into())
    }

    /// The headers that say who asks.
    pub(crate) fn signature(&self, method: &str, uri: &str, body: &[u8]) -> Vec<(&'static str, String)> {
        let time = chrono::Utc::now().timestamp().to_string();
        let signature: Signature = self.key.sign(&[method.as_bytes(), uri.as_bytes(), time.as_bytes(), body].concat());
        vec![("X-Guest-Ticket", self.now().ticket.ticket.clone()), ("X-Auth-Timestamp", time), ("X-Auth-Signature", B64.encode(signature.to_bytes()))]
    }
}

impl Now {
    fn of(ticket: Ticket) -> Self {
        Self { until: Instant::now() + Duration::from_secs(ticket.expires_in), ticket }
    }
}

async fn ask(account: &Account, share: &str, key: &SigningKey) -> Result<Ticket, CloudError> {
    let public = B64.encode(key.verifying_key().to_encoded_point(false).as_bytes());
    account.authorized(|token| {
        let public = public.clone();
        async move { account.cloud.ticket(&token, share, &public).await }
    })
    .await
}

async fn keep_fresh(guest: Weak<Guest>, account: Arc<Account>) {
    loop {
        let Some(left) = guest.upgrade().map(|g| g.now().until.saturating_duration_since(Instant::now())) else { return };
        // In short steps, so that it is noticed when nobody needs it.
        sleep(left.saturating_sub(AHEAD).min(AGAIN).max(Duration::from_secs(1))).await;
        let Some(this) = guest.upgrade() else { return };
        if this.now().until.saturating_duration_since(Instant::now()) > AHEAD {
            continue;
        }
        match ask(&account, &this.share, &this.key).await {
            Ok(ticket) => *this.now() = Now::of(ticket),
            Err(error @ (CloudError::NotFound | CloudError::Gone)) => return tracing::info!(target: "guest", %error, "no more tickets"),
            Err(error) => {
                tracing::warn!(target: "guest", %error, "no new ticket yet");
                sleep(AGAIN).await;
            }
        }
    }
}

impl Share {
    /// What the invitation is about, before anyone signs in.
    pub fn describe(&self) -> String {
        let mut text = rights(&self.role).to_owned();
        if self.require_consent {
            text += " The person at the computer will be asked to let you in.";
        }
        if !self.email_hint.is_empty() {
            text += &format!(" The invitation is for {}.", self.email_hint);
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use p256::{EncodedPoint, ecdsa::{VerifyingKey, signature::Verifier}};
    use serde_json::json;

    use super::*;
    use crate::{storage::Storage, sync::cloud::Cloud, testing::{Reply, serve}};

    const SHARE: &str = "abcdefghijklmnopqrstuv";

    fn account(folder: &tempfile::TempDir, base: &str, token: &str) -> Arc<Account> {
        std::fs::write(folder.path().join("account.json"), json!({"email": "a@b.c", "account_token": token}).to_string()).unwrap();
        Arc::new(Account::load(Storage::open(folder.path()).unwrap(), Cloud::new(base)))
    }

    #[tokio::test]
    async fn a_ticket_is_bound_to_the_key_that_signs() {
        crate::init_tls();
        let (public, count) = (Arc::new(Mutex::new(String::new())), Arc::new(AtomicU32::new(0)));
        let (told, counted) = (public.clone(), count.clone());
        let base = serve(move |r| {
            let fits = r.path == format!("/v1/shares/{SHARE}/ticket") && r.header("authorization") == Some("Bearer t");
            *told.lock().unwrap() = serde_json::from_slice::<serde_json::Value>(&r.body).unwrap()["guest_pubkey"].as_str().unwrap().to_owned();
            let number = counted.fetch_add(1, Ordering::Relaxed);
            // The first is almost over.
            let left = if number == 0 { 1 } else { 600 };
            Reply::json(if fits { 200 } else { 404 }, json!({"ticket": format!("usbgst1.{number}"), "expires_in": left, "hw_id": "hw-9", "device_name": "Office PC", "role": "operator", "require_consent": true, "tailnet": null, "host": null}))
        })
        .await;
        let folder = tempfile::tempdir().unwrap();
        let guest = Guest::join(&account(&folder, &base, "t"), SHARE).await.unwrap();
        assert_eq!((guest.hw_id().as_str(), guest.device_name().as_str()), ("hw-9", "Office PC"));

        let headers = guest.signature("POST", "/webrtc/offer", b"sdp");
        let header = |name| headers.iter().find(|(n, _)| *n == name).unwrap().1.clone();
        assert_eq!(header("X-Guest-Ticket"), "usbgst1.0");
        let key = VerifyingKey::from_encoded_point(&EncodedPoint::from_bytes(B64.decode(&*public.lock().unwrap()).unwrap()).unwrap()).unwrap();
        let signature = Signature::from_slice(&B64.decode(header("X-Auth-Signature")).unwrap()).unwrap();
        key.verify(format!("POST/webrtc/offer{}sdp", header("X-Auth-Timestamp")).as_bytes(), &signature).unwrap();

        for _ in 0..100 {
            if count.load(Ordering::Relaxed) == 2 { break }
            sleep(Duration::from_millis(50)).await;
        }
        sleep(Duration::from_millis(100)).await;
        assert_eq!(guest.signature("GET", "/", b"")[0].1, "usbgst1.1", "a new one, of the same key");
    }

    #[tokio::test]
    async fn refusals_are_told_apart() {
        crate::init_tls();
        for (status, wanted) in [(401, "Sign in"), (404, "not the one"), (410, "has ended"), (429, "Too many"), (500, "could not be opened")] {
            let base = serve(move |_| Reply::json(status, json!({"error": "no"}))).await;
            let folder = tempfile::tempdir().unwrap();
            let error = Guest::join(&account(&folder, &base, "t"), SHARE).await.err().unwrap().to_string();
            assert!(error.contains(wanted), "{status}: {error}");
        }
        let folder = tempfile::tempdir().unwrap();
        assert!(matches!(Guest::join(&account(&folder, "http://127.0.0.1:1", ""), SHARE).await, Err(JoinError::SignIn)));
        assert!(matches!(Guest::join(&account(&folder, "http://127.0.0.1:1", "t"), "../../x").await, Err(JoinError::Other(_))));
    }
}
