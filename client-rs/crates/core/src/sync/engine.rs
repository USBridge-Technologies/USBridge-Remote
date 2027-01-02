//! Moves the vault between this device and the account backend.

use std::sync::Arc;

use super::{ConnectionBook, cloud::{CloudError, Record}, derive_key};
use crate::{account::Account, connection::SavedConnection, crypto::{self, Key256}};

/// How often to retry when other devices keep writing at the same moment.
const MAX_CONFLICTS: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("Wrong passphrase. It does not match this account's synced data.")]
    WrongPassphrase,
    #[error("The synced data is damaged.")]
    Damaged,
    #[error("Other devices keep changing the connections. Try again.")]
    Busy,
    #[error(transparent)]
    Cloud(#[from] CloudError),
}

pub struct SyncEngine {
    pub account: Arc<Account>,
    pub book: Arc<ConnectionBook>,
    /// One pull or push at a time, or they overwrite each other's version.
    running: tokio::sync::Mutex<()>,
}

fn decode(key: &Key256, record: &Record) -> Result<Vec<SavedConnection>, SyncError> {
    let plain = crypto::open(key, &record.sealed()).map_err(|_| SyncError::WrongPassphrase)?;
    serde_json::from_slice(&plain).map_err(|_| SyncError::Damaged)
}

impl SyncEngine {
    pub fn new(account: Arc<Account>, book: Arc<ConnectionBook>) -> Self {
        if let Some(email) = account.email() {
            book.use_account(&email);
        }
        Self { account, book, running: Default::default() }
    }

    pub fn enabled(&self) -> bool {
        self.account.token().is_some() && self.account.sync_key().is_some()
    }

    /// Pulls when the server moved on, then pushes what is pending. Cheap
    /// when nothing changed. Does nothing until sync is set up.
    pub async fn sync(&self) -> Result<(), SyncError> {
        let Some(key) = self.account.sync_key().filter(|_| self.account.token().is_some()) else { return Ok(()) };
        let _one = self.running.lock().await;
        self.account.refresh_if_stale().await;
        self.book.use_account(&self.account.email().unwrap_or_default());
        let cloud = &self.account.cloud;
        let version = self.account.authorized(|t| async move { cloud.vault_version(&t).await }).await?;
        if !self.book.is_current(version) {
            match self.fetch().await? {
                Some(record) => self.book.apply_remote(Some((&decode(&key, &record)?, record.version))),
                None => self.book.apply_remote(None),
            }
        }
        if self.book.state().has_pending() { self.push(&key).await } else { Ok(()) }
    }

    async fn fetch(&self) -> Result<Option<Record>, SyncError> {
        let cloud = &self.account.cloud;
        match self.account.authorized(|t| async move { cloud.vault(&t).await }).await {
            Ok(record) => Ok(Some(record)),
            Err(CloudError::NotFound) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    async fn push(&self, key: &Key256) -> Result<(), SyncError> {
        for _ in 0..MAX_CONFLICTS {
            let outgoing = self.book.outgoing();
            let sealed = &crypto::seal(key, &serde_json::to_vec(&outgoing.rows).expect("rows are plain data"));
            let (cloud, expected) = (&self.account.cloud, outgoing.expected_version);
            match self.account.authorized(|t| async move { cloud.store_vault(&t, sealed, expected).await }).await {
                Ok(version) => {
                    self.book.settle(&outgoing, version);
                    return Ok(());
                }
                Err(CloudError::Conflict(Some(record))) => self.book.apply_remote(Some((&decode(key, &record)?, record.version))),
                Err(CloudError::Conflict(None)) => self.book.apply_remote(None),
                Err(error) => return Err(error.into()),
            }
        }
        Err(SyncError::Busy)
    }

    async fn key_for(&self, passphrase: &str) -> Result<Key256, SyncError> {
        let email = self.account.email().ok_or(CloudError::Unauthorized)?;
        let passphrase = passphrase.to_owned();
        Ok(usbridge_rt::spawn_blocking(move || derive_key(&email, &passphrase)).await.expect("key derivation does not panic"))
    }

    /// Checks the passphrase against the synced data before keeping it.
    pub async fn set_passphrase(&self, passphrase: &str) -> Result<(), SyncError> {
        let key = self.key_for(passphrase).await?;
        if let Some(record) = self.fetch().await? {
            decode(&key, &record)?;
        }
        self.account.set_sync_key(Some(key));
        self.sync().await
    }

    /// Forgotten passphrase: replaces the account's data with what this device
    /// has. Data that only the old passphrase could open is lost.
    pub async fn reset_passphrase(&self, passphrase: &str) -> Result<(), SyncError> {
        // The account's rows are part of what this device has, if it can read them.
        let _ = self.sync().await;
        let key = self.key_for(passphrase).await?;
        let _one = self.running.lock().await;
        let cloud = &self.account.cloud;
        let version = self.account.authorized(|t| async move { cloud.vault_version(&t).await }).await?;
        let outgoing = self.book.outgoing();
        let sealed = &crypto::seal(&key, &serde_json::to_vec(&outgoing.rows).expect("rows are plain data"));
        let stored = self.account.authorized(|t| async move { cloud.store_vault(&t, sealed, version).await }).await?;
        self.account.set_sync_key(Some(key));
        self.book.settle(&outgoing, stored);
        Ok(())
    }

    /// Uploads pending changes while the login still works, then signs out.
    pub async fn sign_out(&self) {
        if let Err(error) = self.sync().await {
            tracing::warn!(target: "sync", %error, "signing out with changes that were not uploaded");
        }
        self.account.sign_out();
        self.book.sign_out();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::{Value, json};

    use super::*;
    use crate::{storage::Storage, sync::cloud::Cloud, testing::{Reply, serve}};

    /// The backend's vault: one record with optimistic versioning.
    async fn backend() -> String {
        let vault: Mutex<Option<Value>> = Mutex::new(None);
        serve(move |request| {
            if request.header("authorization") != Some("Bearer good") {
                return if request.path.ends_with("/refresh") {
                    Reply::json(200, json!({"email": "a@b.c", "account_token": "good"}))
                } else {
                    Reply::json(401, json!({}))
                };
            }
            let mut vault = vault.lock().unwrap();
            let version = vault.as_ref().map_or(0, |v| v["version"].as_i64().unwrap());
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/v1/sync/connections/meta") => Reply::json(200, json!({"version": version})),
                ("GET", _) => vault.clone().map_or(Reply::json(404, json!({})), |v| Reply::json(200, v)),
                _ => {
                    let mut body: Value = serde_json::from_slice(&request.body).unwrap();
                    if body["expected_version"] != version {
                        return Reply::json(409, json!({"error": "conflict", "current": *vault}));
                    }
                    body["version"] = json!(version + 1);
                    *vault = Some(body);
                    Reply::json(200, json!({"version": version + 1}))
                }
            }
        })
        .await
    }

    fn device(base: &str, token: &str) -> (tempfile::TempDir, SyncEngine) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("account.json"), format!(r#"{{"email":"a@b.c","account_token":"{token}"}}"#)).unwrap();
        let engine = start(base, dir.path());
        (dir, engine)
    }

    /// The client starting with what is on disk.
    fn start(base: &str, dir: &std::path::Path) -> SyncEngine {
        let storage = Storage::open(dir).unwrap();
        let account = Arc::new(Account::load(storage.clone(), Cloud::new(base)));
        SyncEngine::new(account, Arc::new(ConnectionBook::load(storage)))
    }

    fn row(key: &str) -> SavedConnection {
        SavedConnection { internal_host: format!("host-{key}"), master_key: key.into(), ..Default::default() }
    }

    fn hosts(engine: &SyncEngine) -> Vec<String> {
        let mut hosts: Vec<_> = engine.book.rows().into_iter().map(|r| r.internal_host).collect();
        hosts.sort();
        hosts
    }

    #[tokio::test]
    async fn two_devices_converge_through_conflicts_and_deletions() {
        let base = backend().await;
        let ((_a, one), (_b, two)) = (device(&base, "good"), device(&base, "good"));
        one.set_passphrase("p").await.unwrap();
        two.set_passphrase("p").await.unwrap();
        one.book.add(row("1"), true);
        two.book.add(row("2"), true);
        one.sync().await.unwrap();
        two.sync().await.unwrap();
        one.sync().await.unwrap();
        assert_eq!(hosts(&one), ["host-1", "host-2"]);
        assert_eq!(hosts(&two), hosts(&one));

        let index = two.book.rows().iter().position(|r| r.master_key == "1").unwrap();
        two.book.remove(index);
        two.sync().await.unwrap();
        one.sync().await.unwrap();
        assert_eq!(hosts(&one), ["host-2"]);
    }

    #[tokio::test]
    async fn a_restart_brings_the_accounts_rows_back_and_deletes_none() {
        let base = backend().await;
        let ((_a, one), (dir, two)) = (device(&base, "good"), device(&base, "good"));
        one.set_passphrase("p").await.unwrap();
        one.book.add(row("1"), true);
        one.sync().await.unwrap();
        two.set_passphrase("p").await.unwrap();
        drop(two);

        let two = start(&base, dir.path());
        two.sync().await.unwrap();
        assert_eq!(hosts(&two), ["host-1"], "nothing changed on the server, and still");
        drop(two);

        // Added before the first sync, which then has something to push.
        let two = start(&base, dir.path());
        two.book.add(row("2"), true);
        two.sync().await.unwrap();
        one.sync().await.unwrap();
        assert_eq!(hosts(&one), ["host-1", "host-2"]);
        drop(two);

        let two = start(&base, dir.path());
        two.reset_passphrase("new").await.unwrap();
        one.set_passphrase("new").await.unwrap();
        assert_eq!(hosts(&one), ["host-1", "host-2"]);
    }

    #[tokio::test]
    async fn wrong_passphrase_is_reported_and_not_kept() {
        let base = backend().await;
        let ((_a, one), (_b, two)) = (device(&base, "good"), device(&base, "good"));
        one.set_passphrase("right").await.unwrap();
        one.book.add(row("1"), true);
        one.sync().await.unwrap();
        assert!(matches!(two.set_passphrase("wrong").await, Err(SyncError::WrongPassphrase)));
        assert!(!two.enabled());
        two.reset_passphrase("new").await.unwrap();
        assert!(matches!(one.set_passphrase("right").await, Err(SyncError::WrongPassphrase)));
    }

    #[tokio::test]
    async fn expired_token_is_renewed_once() {
        let base = backend().await;
        let (_dir, engine) = device(&base, "old");
        engine.set_passphrase("p").await.unwrap();
        assert_eq!(engine.account.token().as_deref(), Some("good"));
        assert!(!engine.account.session_expired());
    }

    #[tokio::test]
    async fn sign_out_uploads_first() {
        let base = backend().await;
        let ((_a, one), (_b, two)) = (device(&base, "good"), device(&base, "good"));
        one.set_passphrase("p").await.unwrap();
        one.book.add(row("1"), true);
        one.sign_out().await;
        assert!(!one.enabled());
        assert_eq!(hosts(&one), ["host-1"], "device rows survive");
        two.set_passphrase("p").await.unwrap();
        assert_eq!(hosts(&two), ["host-1"]);
        two.sign_out().await;
        assert!(hosts(&two).is_empty(), "cloud rows do not");
    }
}
