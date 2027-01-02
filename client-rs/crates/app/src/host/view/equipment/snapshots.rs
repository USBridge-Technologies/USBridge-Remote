//! The snapshots of the backup drive.

use super::port::refusal;
use crate::{
    host::{Facts, devices::{self, Kind}, view::{first, size}},
    ui::SnapshotRow,
};

/// The snapshots, and why none of them can be mounted now.
pub fn snapshots(facts: &Facts) -> (Vec<SnapshotRow>, String) {
    // One takes the place of whatever is shared now, and so no more of the port.
    let refusal = refusal(facts, Kind::Mtp, None, "").unwrap_or_default();
    let rows = facts.snapshots.iter().map(|s| {
        let mounted = s.connected || devices::connected(&facts.devices).any(|d| devices::kind(d) == Kind::Mtp && d.name == s.name);
        SnapshotRow {
            name: s.name.as_str().into(),
            date: first(&[&s.date, &s.name]).into(),
            size: if s.size_human.is_empty() { size(s.size) } else { s.size_human.clone() }.into(),
            files: format!("{} file{}", s.files_count, if s.files_count == 1 { "" } else { "s" }).into(),
            latest: s.is_latest,
            mounted,
            locked: !mounted && !refusal.is_empty(),
        }
    }).collect();
    (rows, refusal)
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use crate::{host::view::{sections, tests::host}, ui::HostPage};

    #[test]
    fn only_a_button_leads_to_the_snapshots() {
        let mut kvm = host("USBridge", vec![]);
        kvm.facts.drives = vec![Drive { name: "data".into(), source_type: "mtp".into(), ..Default::default() }];
        kvm.facts.snapshots = vec![Snapshot { name: "a".into(), connected: true, ..Default::default() }];
        let backups = sections(&kvm, HostPage::Storage).pop().unwrap();
        assert_eq!(backups.rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mtp:data"]);
        assert_eq!(backups.actions[0].id, "snapshots");
    }
}
