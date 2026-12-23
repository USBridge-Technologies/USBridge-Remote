//! The signed-in USBridge account and this device's sync key.

use std::{sync::{Mutex, MutexGuard, PoisonError}, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;

use crate::{
    crypto::Key256,
    storage::Storage,
    sync::cloud::{Cloud, CloudError, License, LoginStart},
};

const FILE: &str = "account.json";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const LOGIN_POLL: Duration = Duration::from_secs(2);
/// Tokens live 30 days and are renewed this long before they end.
const REFRESH_AHEAD_SECS: i64 = 10 * 24 * 3600;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    #[serde(skip_serializing_if = "String::is_empty")]
    email: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    account_token: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    sync_key_b64: String,
}

#[derive(Default)]
struct Inner {
    saved: Saved,
    expired: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum LoginError {
    #[error("The login link expired. Try again.")]
    Expired,
    #[error("The login was not finished in time. Try again.")]
    TimedOut,
    #[error(transparent)]
    Cloud(#[from] CloudError),
}

pub struct Account {
    storage: Storage,
    pub cloud: Cloud,
    inner: Mutex<Inner>,
    /// Serializes renewals, so a burst of 401s causes one request.
    refreshing: tokio::sync::Mutex<()>,
}

impl Account {
    pub fn load(storage: Storage, cloud: Cloud) -> Self {
        let inner = Inner { saved: storage.load(FILE), expired: false };
        Self { storage, cloud, inner: Mutex::new(inner), refreshing: Default::default() }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<R>(&self, change: impl FnOnce(&mut Inner) -> R) -> R {
        let mut inner = self.lock();
        let result = change(&mut inner);
        if let Err(error) = self.storage.save(FILE, &inner.saved) {
            tracing::error!(target: "account", %error, "could not save the account");
        }
        result
    }

    pub fn email(&self) -> Option<String> {
        Some(self.lock().saved.email.clone()).filter(|e| !e.is_empty())
    }

    pub fn token(&self) -> Option<String> {
        Some(self.lock().saved.account_token.clone()).filter(|t| !t.is_empty())
    }

    pub fn sync_key(&self) -> Option<Key256> {
        B64.decode(&self.lock().saved.sync_key_b64).ok()?.try_into().ok()
    }

    /// The backend rejected this login and would not renew it.
    pub fn session_expired(&self) -> bool {
        self.lock().expired
    }

    pub fn set_sync_key(&self, key: Option<Key256>) {
        self.change(|i| i.saved.sync_key_b64 = key.map(|k| B64.encode(k)).unwrap_or_default());
    }

    pub async fn start_login(&self) -> Result<LoginStart, LoginError> {
        Ok(self.cloud.login_start().await?)
    }

    /// Waits for the browser login. Drop the future to cancel.
    pub async fn finish_login(&self, code: &str) -> Result<(), LoginError> {
        let deadline = Instant::now() + LOGIN_TIMEOUT;
        while Instant::now() < deadline {
            tokio::time::sleep(LOGIN_POLL).await;
            // A failed poll is a network hiccup until the deadline says otherwise.
            let Ok(poll) = self.cloud.login_poll(code).await else { continue };
            match poll.status.as_str() {
                "expired" => return Err(LoginError::Expired),
                "complete" => {
                    self.change(|i| {
                        // The key belongs to one account's passphrase.
                        if !i.saved.email.eq_ignore_ascii_case(&poll.email) {
                            i.saved.sync_key_b64.clear();
                        }
                        i.saved.email = poll.email;
                        i.saved.account_token = poll.account_token;
                        i.expired = false;
                    });
                    return Ok(());
                }
                _ => {}
            }
        }
        Err(LoginError::TimedOut)
    }

    /// Renews the token after `rejected` got a 401. Returns the current one
    /// when another task already renewed it.
    pub async fn refresh(&self, rejected: &str) -> Result<String, CloudError> {
        let _one = self.refreshing.lock().await;
        let token = self.token().ok_or(CloudError::Unauthorized)?;
        if token != rejected {
            return Ok(token);
        }
        match self.cloud.refresh(&token).await {
            Ok(fresh) if !fresh.account_token.is_empty() => self.change(|i| {
                // Signed out, or in as someone else, while the request ran.
                if i.saved.account_token != token || !(fresh.email.is_empty() || fresh.email.eq_ignore_ascii_case(&i.saved.email)) {
                    return Err(CloudError::Unauthorized);
                }
                i.saved.account_token = fresh.account_token.clone();
                i.expired = false;
                Ok(fresh.account_token)
            }),
            Ok(_) => Err(CloudError::Rejected("the account service returned no token".into())),
            Err(error) => {
                if matches!(error, CloudError::Unauthorized) {
                    self.lock().expired = true;
                }
                Err(error)
            }
        }
    }

    pub async fn refresh_if_stale(&self) {
        let Some(token) = self.token() else { return };
        if token_expiry(&token).is_some_and(|exp| exp - chrono::Utc::now().timestamp() < REFRESH_AHEAD_SECS)
            && let Err(error) = self.refresh(&token).await
        {
            tracing::warn!(target: "account", %error, "could not renew the session");
        }
    }

    /// Runs `call` with the token, once more with a renewed one after a 401.
    pub async fn authorized<T, F: Future<Output = Result<T, CloudError>>>(&self, call: impl Fn(String) -> F) -> Result<T, CloudError> {
        let token = self.token().ok_or(CloudError::Unauthorized)?;
        match call(token.clone()).await {
            Err(CloudError::Unauthorized) => call(self.refresh(&token).await?).await,
            result => result,
        }
    }

    pub async fn licenses(&self) -> Result<Vec<License>, CloudError> {
        self.authorized(|token| async move { self.cloud.licenses(&token).await }).await
    }

    pub async fn delete(&self) -> Result<(), CloudError> {
        self.authorized(|token| async move { self.cloud.delete_account(&token).await }).await?;
        self.sign_out();
        Ok(())
    }

    pub fn sign_out(&self) {
        self.change(|i| *i = Inner::default());
    }
}

/// `exp` of a `<email>.<exp>.<signature>` token. A renewal hint only.
fn token_expiry(token: &str) -> Option<i64> {
    let mut parts = token.trim().split('.');
    let exp = parts.nth(1)?.parse().ok()?;
    (parts.count() == 1 && exp > 0).then_some(exp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_hint() {
        assert_eq!(token_expiry("abc.1700000000.sig"), Some(1_700_000_000));
        for bad in ["", "a.b.c", "a.1", "a.1.b.c", "a.-5.c"] {
            assert_eq!(token_expiry(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_the_go_file_and_signs_out() {
        crate::init_tls();
        let dir = tempfile::tempdir().unwrap();
        let key = B64.encode([7u8; 32]);
        std::fs::write(dir.path().join(FILE), format!(r#"{{"email":"a@b.c","account_token":"t","sync_key_b64":"{key}"}}"#)).unwrap();
        let account = Account::load(Storage::open(dir.path()).unwrap(), Cloud::default());
        assert_eq!((account.email().as_deref(), account.sync_key()), (Some("a@b.c"), Some([7; 32])));
        account.sign_out();
        let again = Account::load(Storage::open(dir.path()).unwrap(), Cloud::default());
        assert!(again.token().is_none() && again.sync_key().is_none());
    }
}
