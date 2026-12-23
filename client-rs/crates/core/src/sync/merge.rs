//! Reconciling this device's rows with the account's copy. Pure functions.
//!
//! The sync key is the master key, and one agent can be saved twice (a LAN
//! address and a DNS name, say). So rows pair up one-to-one, by address first.

use std::collections::HashSet;

use crate::connection::{Origin, SavedConnection, first_non_empty};

pub type Keys = HashSet<String>;

struct Matcher<'a> {
    locals: Vec<(&'a SavedConnection, bool)>,
}

enum Match<'a> {
    Local(&'a SavedConnection),
    /// A repeat of a row that is already paired.
    Repeat,
    None,
}

impl<'a> Matcher<'a> {
    fn new(locals: &'a [SavedConnection]) -> Self {
        Self { locals: locals.iter().filter(|c| c.origin == Origin::Local).map(|c| (c, false)).collect() }
    }

    fn take(&mut self, remote: &SavedConnection) -> Match<'a> {
        let key = remote.sync_key();
        let same_key = |c: &SavedConnection| c.sync_key() == key;
        if let Some((c, used)) = self.locals.iter_mut().find(|(c, used)| !used && same_key(c) && c.shares_address(remote)) {
            *used = true;
            return Match::Local(c);
        }
        if self.locals.iter().any(|(c, used)| *used && same_key(c) && c.shares_address(remote)) {
            return Match::Repeat;
        }
        match self.locals.iter_mut().find(|(c, used)| !used && same_key(c)) {
            Some((c, used)) => {
                *used = true;
                Match::Local(c)
            }
            None => Match::None,
        }
    }
}

/// One row for a local and cloud match: this device's, with blanks filled in.
fn coalesce(local: &SavedConnection, remote: &SavedConnection) -> SavedConnection {
    let mut out = local.clone();
    for (mine, theirs) in [
        (&mut out.internal_host, &remote.internal_host),
        (&mut out.tailscale_host, &remote.tailscale_host),
        (&mut out.master_key, &remote.master_key),
        (&mut out.remote_os, &remote.remote_os),
        (&mut out.remote_protocol, &remote.remote_protocol),
        (&mut out.hw_id, &remote.hw_id),
    ] {
        if mine.trim().is_empty() {
            *mine = theirs.trim().to_owned();
        }
    }
    out.host = first_non_empty([&out.internal_host, &out.tailscale_host, &out.host, &remote.host]).to_owned();
    out.origin = Origin::Local;
    out
}

fn contains(rows: &[SavedConnection], row: &SavedConnection) -> bool {
    let (key, no_address) = (row.sync_key(), row.addresses().next().is_none());
    rows.iter().any(|o| o.sync_key() == key && (no_address || o.shares_address(row)))
}

/// Remote rows, each paired with its local one or added as a cloud row.
/// `skip` holds keys that must not come back as cloud rows.
fn pair_remote(remote: &[SavedConnection], locals: &[SavedConnection], skip: &Keys) -> Vec<SavedConnection> {
    let mut matcher = Matcher::new(locals);
    let mut out: Vec<SavedConnection> = Vec::with_capacity(remote.len() + locals.len());
    let mut overlay: Vec<SavedConnection> = Vec::new();
    for row in remote {
        match matcher.take(row) {
            Match::Repeat => {}
            Match::Local(local) => out.push(coalesce(local, row)),
            Match::None if skip.contains(&row.sync_key()) || contains(&overlay, row) => {}
            Match::None => {
                let row = SavedConnection { origin: Origin::Cloud, ..row.clone() };
                overlay.push(row.clone());
                out.push(row);
            }
        }
    }
    out
}

/// First sync with an account: the union of both lists.
pub fn merge_first(remote: &[SavedConnection], locals: &[SavedConnection]) -> Vec<SavedConnection> {
    let mut out = pair_remote(remote, locals, &Keys::new());
    for row in locals.iter().filter(|c| c.origin == Origin::Local) {
        if !contains(&out, row) {
            out.push(row.clone());
        }
    }
    out
}

/// Later syncs: the remote list wins. A local row that was in the account
/// (`confirmed`) and is now missing was deleted elsewhere, unless the user
/// keeps it on this device only.
pub fn adopt(remote: &[SavedConnection], locals: &[SavedConnection], confirmed: &Keys, local_only: &Keys) -> Vec<SavedConnection> {
    let mut out = pair_remote(remote, locals, local_only);
    let adopted: Keys = out.iter().map(SavedConnection::sync_key).collect();
    for row in locals.iter().filter(|c| c.origin == Origin::Local) {
        let key = row.sync_key();
        let deleted_elsewhere = !adopted.contains(&key) && confirmed.contains(&key) && !local_only.contains(&key);
        if !deleted_elsewhere && !contains(&out, row) {
            out.push(row.clone());
        }
    }
    out
}

/// The account's copy: cloud rows plus the local ones that belong there.
pub fn payload(rows: &[SavedConnection], wanted: &Keys, local_only: &Keys) -> Vec<SavedConnection> {
    rows.iter()
        .filter(|c| {
            let key = c.sync_key();
            !local_only.contains(&key) && (c.origin == Origin::Cloud || wanted.contains(&key))
        })
        .map(|c| SavedConnection { origin: Origin::Local, ..c.clone() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, host: &str, key: &str) -> SavedConnection {
        SavedConnection { name: name.into(), internal_host: host.into(), host: host.into(), master_key: key.into(), ..Default::default() }
    }

    fn keys(list: &[&str]) -> Keys {
        list.iter().map(|k| format!("k|{k}")).collect()
    }

    fn names(rows: &[SavedConnection]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn first_sync_is_a_union_that_keeps_local_fields() {
        let mut remote = row("cloud name", "a", "1");
        remote.tailscale_host = "100.64.0.1".into();
        let merged = merge_first(&[remote, row("only cloud", "b", "2")], &[row("mine", "a", "1"), row("only local", "c", "3")]);
        assert_eq!(names(&merged), ["mine", "only cloud", "only local"]);
        assert_eq!((merged[0].tailscale_host.as_str(), merged[0].origin), ("100.64.0.1", Origin::Local));
        assert_eq!(merged[1].origin, Origin::Cloud);
    }

    #[test]
    fn row_deleted_on_another_device_goes_away() {
        let local = [row("synced", "a", "1"), row("never uploaded", "b", "2")];
        assert_eq!(names(&adopt(&[], &local, &keys(&["1"]), &Keys::new())), ["never uploaded"]);
        assert_eq!(names(&adopt(&[], &local, &keys(&["1"]), &keys(&["1"]))), ["synced", "never uploaded"]);
    }

    #[test]
    fn two_addresses_of_one_agent_stay_two_rows() {
        let rows = [row("lan", "a", "1"), row("dns", "b", "1")];
        assert_eq!(names(&adopt(&rows, &rows, &keys(&["1"]), &Keys::new())), ["lan", "dns"]);
        let reversed = [rows[1].clone(), rows[0].clone()];
        assert_eq!(names(&adopt(&reversed, &rows, &keys(&["1"]), &Keys::new())), ["dns", "lan"]);
    }

    #[test]
    fn repeats_in_the_account_collapse() {
        let r = row("x", "a", "1");
        assert_eq!(adopt(&[r.clone(), r.clone()], &[], &Keys::new(), &Keys::new()).len(), 1);
        assert_eq!(adopt(&[r.clone(), r.clone()], &[r], &Keys::new(), &Keys::new()).len(), 1);
    }

    #[test]
    fn local_only_rows_do_not_come_back_or_go_up() {
        let r = row("x", "a", "1");
        assert!(adopt(std::slice::from_ref(&r), &[], &Keys::new(), &keys(&["1"])).is_empty());
        assert!(payload(std::slice::from_ref(&r), &keys(&["1"]), &keys(&["1"])).is_empty());
        assert!(payload(std::slice::from_ref(&r), &Keys::new(), &Keys::new()).is_empty());
        let cloud = SavedConnection { origin: Origin::Cloud, ..r };
        assert_eq!(payload(&[cloud], &Keys::new(), &Keys::new())[0].origin, Origin::Local);
    }
}
