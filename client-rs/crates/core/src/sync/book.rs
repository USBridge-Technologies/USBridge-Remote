//! The saved connections, their files, and what has yet to reach the account.

use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

use super::merge::{self, Keys};
use crate::{
    connection::{self, Origin, SavedConnection},
    storage::Storage,
};

const STATE_FILE: &str = "connections_sync_state.json";

/// `synced_keys` only holds what the server confirmed. Local changes it has
/// not seen are kept as pending, so a failed push is never mistaken for a
/// deletion on another device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncState {
    pub account_email: String,
    pub version: i64,
    pub synced_keys: Vec<String>,
    pub local_only_keys: Vec<String>,
    pub pending_adds: Vec<String>,
    pub pending_deletes: Vec<String>,
    pub dirty: bool,
}

fn insert(keys: &mut Vec<String>, key: &str) {
    if !keys.iter().any(|k| k == key) {
        keys.push(key.to_owned());
    }
}

fn remove(keys: &mut Vec<String>, key: &str) {
    keys.retain(|k| k != key);
}

fn set(keys: &[String]) -> Keys {
    keys.iter().cloned().collect()
}

fn unique_keys(rows: &[SavedConnection]) -> Vec<String> {
    let mut keys = Vec::new();
    rows.iter().for_each(|r| insert(&mut keys, &r.sync_key()));
    keys
}

impl SyncState {
    pub fn has_pending(&self) -> bool {
        self.dirty || !self.pending_adds.is_empty() || !self.pending_deletes.is_empty()
    }

    fn wanted(&self) -> Keys {
        let mut keys = set(&self.synced_keys);
        keys.extend(self.pending_adds.iter().cloned());
        self.pending_deletes.iter().for_each(|k| {
            keys.remove(k);
        });
        keys
    }

    fn upload(&mut self, key: &str) {
        insert(&mut self.pending_adds, key);
        remove(&mut self.pending_deletes, key);
        remove(&mut self.local_only_keys, key);
        self.dirty = true;
    }

    fn withdraw(&mut self, key: &str) {
        remove(&mut self.pending_adds, key);
        insert(&mut self.pending_deletes, key);
        self.dirty = true;
    }
}

struct Inner {
    rows: Vec<SavedConnection>,
    state: SyncState,
    /// The account's rows are not kept on disk. Until they have been fetched,
    /// the version in `state` says nothing, and a push would delete them.
    fetched: bool,
    /// Counts edits, so a push knows whether more arrived while it ran.
    edits: u64,
}

pub struct ConnectionBook {
    storage: Storage,
    inner: Mutex<Inner>,
}

/// What a push sends, and what it needs to settle afterwards.
pub struct Outgoing {
    pub rows: Vec<SavedConnection>,
    pub expected_version: i64,
    state: SyncState,
    edits: u64,
}

impl ConnectionBook {
    pub fn load(storage: Storage) -> Self {
        let rows = connection::clean_loaded(storage.load(connection::FILE));
        let state = storage.load(STATE_FILE);
        Self { storage, inner: Mutex::new(Inner { rows, state, fetched: false, edits: 0 }) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, inner: &Inner) {
        let local: Vec<_> = inner.rows.iter().filter(|r| r.origin == Origin::Local).collect();
        let saved = self.storage.save(connection::FILE, &local).and_then(|()| self.storage.save(STATE_FILE, &inner.state));
        if let Err(error) = saved {
            tracing::error!(target: "storage", %error, "could not save connections");
        }
    }

    fn edit<R>(&self, change: impl FnOnce(&mut Inner) -> R) -> R {
        let mut inner = self.lock();
        let result = change(&mut inner);
        inner.edits += 1;
        self.save(&inner);
        result
    }

    pub fn rows(&self) -> Vec<SavedConnection> {
        self.lock().rows.clone()
    }

    pub fn get(&self, index: usize) -> Option<SavedConnection> {
        self.lock().rows.get(index).cloned()
    }

    /// Whether the account's rows, as of `version`, are among `rows`.
    pub fn is_current(&self, version: i64) -> bool {
        let inner = self.lock();
        inner.fetched && inner.state.version == version
    }

    pub fn state(&self) -> SyncState {
        self.lock().state.clone()
    }

    /// Adds a row, naming it when it has no name. Returns its index.
    pub fn add(&self, mut row: SavedConnection, sync: bool) -> usize {
        self.edit(|inner| {
            row.normalize();
            row.origin = Origin::Local;
            if row.name.trim().is_empty() {
                row.name = connection::next_name(&inner.rows);
            }
            if sync {
                inner.state.upload(&row.sync_key());
            }
            inner.rows.push(row);
            inner.rows.len() - 1
        })
    }

    /// Replaces a row, keeping it in the account if it was there.
    pub fn update(&self, index: usize, mut row: SavedConnection) {
        self.edit(|inner| {
            let Some(old) = inner.rows.get(index) else { return };
            let (synced, old_key) = (Self::synced(old, &inner.state), old.sync_key());
            row.normalize();
            row.origin = Origin::Local;
            let key = row.sync_key();
            inner.rows[index] = row;
            if synced {
                if key != old_key && !inner.rows.iter().any(|r| r.sync_key() == old_key) {
                    inner.state.withdraw(&old_key);
                }
                inner.state.upload(&key);
            }
        });
    }

    /// Notes on the rows of a machine what it said of itself, and says whether
    /// that is news. Rows that live in the account stay there.
    pub fn identify(&self, key: &str, os: &str, protocol: &str) -> bool {
        let said = |mine: &str, said: &str| if said.trim().is_empty() { mine.to_owned() } else { said.trim().to_owned() };
        let named = |row: &SavedConnection| (said(&row.remote_os, os), said(&row.remote_protocol, protocol));
        let news = |row: &SavedConnection| row.sync_key() == key && named(row) != (row.remote_os.clone(), row.remote_protocol.clone());
        if !self.rows().iter().any(news) {
            return false;
        }
        self.edit(|inner| {
            for row in inner.rows.iter_mut().filter(|r| news(r)) {
                if Self::synced(row, &inner.state) {
                    inner.state.upload(key);
                }
                (row.remote_os, row.remote_protocol) = named(row);
            }
        });
        true
    }

    pub fn remove(&self, index: usize) -> Option<SavedConnection> {
        self.edit(|inner| {
            let row = (index < inner.rows.len()).then(|| inner.rows.remove(index))?;
            let key = row.sync_key();
            // A second row for the same agent still needs the key.
            if inner.state.wanted().contains(&key) {
                if inner.rows.iter().any(|r| r.sync_key() == key) {
                    inner.state.dirty = true;
                } else {
                    inner.state.withdraw(&key);
                }
            }
            Some(row)
        })
    }

    /// Moves a row into the account, or keeps it on this device only.
    pub fn set_synced(&self, index: usize, sync: bool) {
        self.edit(|inner| {
            let Some(row) = inner.rows.get_mut(index) else { return };
            row.origin = Origin::Local;
            let key = row.sync_key();
            if sync {
                inner.state.upload(&key);
            } else {
                inner.state.withdraw(&key);
                insert(&mut inner.state.local_only_keys, &key);
            }
        });
    }

    fn synced(row: &SavedConnection, state: &SyncState) -> bool {
        let key = row.sync_key();
        row.origin == Origin::Cloud || (!state.local_only_keys.contains(&key) && state.wanted().contains(&key))
    }

    pub fn is_synced(&self, index: usize) -> bool {
        let inner = self.lock();
        inner.rows.get(index).is_some_and(|r| Self::synced(r, &inner.state))
    }

    /// Drops the account's rows; this device's stay.
    pub fn sign_out(&self) {
        let mut inner = self.lock();
        inner.rows.retain(|r| r.origin == Origin::Local);
        inner.fetched = false;
        self.save(&inner);
    }

    /// State belongs to one account; another one starts from nothing.
    pub fn use_account(&self, email: &str) {
        let email = email.trim().to_lowercase();
        let mut inner = self.lock();
        if inner.state.account_email != email {
            inner.state = SyncState { account_email: email, ..Default::default() };
            inner.fetched = false;
            self.save(&inner);
        }
    }

    /// Applies the server's copy, `None` when the account has no data yet.
    pub fn apply_remote(&self, remote: Option<(&[SavedConnection], i64)>) {
        let mut inner = self.lock();
        inner.fetched = true;
        let Inner { rows, state, .. } = &mut *inner;
        rows.retain(|r| r.origin == Origin::Local);
        let Some((remote, version)) = remote else {
            state.version = 0;
            state.synced_keys.clear();
            state.pending_deletes.clear();
            self.save(&inner);
            return;
        };
        let deleting = set(&state.pending_deletes);
        let visible: Vec<_> = remote.iter().filter(|r| !deleting.contains(&r.sync_key())).cloned().collect();
        *rows = if state.version > 0 {
            let mut confirmed = set(&state.synced_keys);
            state.pending_adds.iter().for_each(|k| {
                confirmed.remove(k);
            });
            merge::adopt(&visible, rows, &confirmed, &set(&state.local_only_keys))
        } else {
            merge::merge_first(&visible, rows)
        };
        state.version = version;
        state.synced_keys = unique_keys(remote);
        let remaining = set(&state.synced_keys);
        state.pending_deletes.retain(|k| remaining.contains(k));
        self.save(&inner);
    }

    pub fn outgoing(&self) -> Outgoing {
        let inner = self.lock();
        let rows = merge::payload(&inner.rows, &inner.state.wanted(), &set(&inner.state.local_only_keys));
        Outgoing { rows, expected_version: inner.state.version, state: inner.state.clone(), edits: inner.edits }
    }

    /// Records that the server accepted `sent`; later edits stay pending.
    pub fn settle(&self, sent: &Outgoing, version: i64) {
        let mut inner = self.lock();
        let edited = inner.edits != sent.edits;
        let state = &mut inner.state;
        state.version = version;
        state.synced_keys = unique_keys(&sent.rows);
        state.pending_adds.retain(|k| !sent.state.pending_adds.contains(k));
        state.pending_deletes.retain(|k| !sent.state.pending_deletes.contains(k));
        state.dirty = edited;
        self.save(&inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::AgentKind;

    fn book() -> (tempfile::TempDir, ConnectionBook) {
        let dir = tempfile::tempdir().unwrap();
        let book = ConnectionBook::load(Storage::open(dir.path()).unwrap());
        book.use_account("a@b.c");
        (dir, book)
    }

    fn row(host: &str, key: &str) -> SavedConnection {
        SavedConnection { internal_host: host.into(), master_key: key.into(), ..Default::default() }
    }

    #[test]
    fn failed_push_is_not_a_remote_deletion() {
        let (_dir, book) = book();
        book.apply_remote(Some((&[row("a", "1")], 3)));
        book.add(row("b", "2"), true);
        // The push failed; the next pull still lacks row 2.
        book.apply_remote(Some((&[row("a", "1")], 4)));
        assert_eq!(book.rows().len(), 2);
        assert_eq!(book.outgoing().rows.len(), 2);
    }

    #[test]
    fn a_machine_says_once_what_it_is() {
        let (_dir, book) = book();
        book.add(row("mine", "1"), false);
        book.apply_remote(Some((&[row("cloud", "9")], 1)));
        assert!(book.rows().iter().all(|r| r.kind().is_none()));
        assert!(book.identify("k|1", "windows", "") && book.identify("k|9", "USBridge OS", "pro"));
        let of = |key: &str| book.rows().into_iter().find(|r| r.sync_key() == key).unwrap();
        assert_eq!((of("k|1").kind(), of("k|9").kind()), (Some(AgentKind::Software), Some(AgentKind::Kvm)));
        assert_eq!((of("k|9").origin, of("k|9").remote_protocol.as_str()), (Origin::Cloud, "pro"));
        assert!(!book.identify("k|9", "USBridge OS", "") && !book.identify("k|other", "linux", ""), "nothing new");
    }

    #[test]
    fn unsent_deletion_does_not_come_back() {
        let (_dir, book) = book();
        let index = book.add(row("a", "1"), true);
        book.settle(&book.outgoing(), 1);
        assert!(!book.state().has_pending());
        book.remove(index);
        book.apply_remote(Some((&[row("a", "1")], 2)));
        assert!(book.rows().is_empty());
        assert!(book.state().has_pending());
    }

    #[test]
    fn edits_during_a_push_stay_pending() {
        let (_dir, book) = book();
        book.add(row("a", "1"), true);
        let sent = book.outgoing();
        book.add(row("b", "2"), true);
        book.settle(&sent, 1);
        assert!(book.state().has_pending());
        assert_eq!(book.state().pending_adds, ["k|2"]);
    }

    #[test]
    fn sign_out_keeps_device_rows_and_reload_restores_them() {
        let (dir, book) = book();
        book.add(row("a", "1"), false);
        book.apply_remote(Some((&[row("cloud", "9")], 1)));
        assert_eq!(book.rows().len(), 2);
        book.sign_out();
        assert_eq!(book.rows().len(), 1);
        let again = ConnectionBook::load(Storage::open(dir.path()).unwrap());
        assert_eq!(again.rows(), book.rows());
    }

    #[test]
    fn toggling_sync_and_changing_the_key() {
        let (_dir, book) = book();
        let i = book.add(row("a", "1"), true);
        assert!(book.is_synced(i));
        book.update(i, row("a", "2"));
        assert!(book.is_synced(i));
        assert_eq!(book.state().pending_deletes, ["k|1"]);
        book.set_synced(i, false);
        assert!(!book.is_synced(i) && book.outgoing().rows.is_empty());
    }

    #[test]
    fn another_account_starts_clean() {
        let (_dir, book) = book();
        book.add(row("a", "1"), true);
        book.use_account("A@B.C ");
        assert!(book.is_synced(0));
        book.use_account("other@b.c");
        assert!(!book.is_synced(0));
    }

    #[test]
    fn out_of_range_indexes_are_ignored() {
        let (_dir, book) = book();
        assert!(book.remove(5).is_none());
        book.update(5, row("a", "1"));
        book.set_synced(5, true);
        assert!(book.rows().is_empty() && !book.is_synced(5));
    }
}
