//! The snapshots of the backup drive.


use super::port::refusal;
use crate::{
    host::{Facts, devices::{self, Kind}, view::{Action, Row, first, size}},
    ui::{Sign, SnapshotRow},
};

/// The snapshot that is mounted, or else the newest.
pub(super) fn snapshot(facts: &Facts) -> Option<Row> {
    let (rows, _) = snapshots(facts);
    let newest = || rows.iter().find(|s| s.latest).or_else(|| rows.iter().max_by_key(|s| &s.date));
    let shown = rows.iter().find(|s| s.mounted).or_else(newest)?;
    let id = format!("snapshot:{}", shown.name);
    let act = if shown.mounted { Action::new(&id, "Unmount").danger() } else { Action::new(&id, "Mount").strong() };
    let mut row = Row::device(Sign::History, &id, "Snapshot").note(format!("{} · {}", shown.date, shown.files)).actions([act.locked(shown.locked)]);
    row.on = shown.mounted;
    if shown.latest {
        row = row.tag("Latest", false);
    }
    Some(if shown.mounted { row.tag("Mounted", true) } else { row })
}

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

    use crate::{host::{Host, view::{sections, tests::host}}, ui::HostPage};

    #[test]
    fn the_mounted_snapshot_or_the_newest_is_below_the_backup_drive() {
        let mut kvm = host("USBridge", vec![]);
        kvm.facts.drives = vec![Drive { name: "data".into(), source_type: "mtp".into(), ..Default::default() }];
        let section = |kvm: &Host| sections(kvm, HostPage::Storage).pop().unwrap();
        let backups = |kvm: &Host| section(kvm).rows;
        assert_eq!(backups(&kvm).iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["mtp:data"], "nothing without snapshots");
        assert_eq!(section(&kvm).actions[0].id, "snapshots");
        let snapshot = |name: &str| Snapshot { name: name.into(), date: name.into(), is_latest: name == "c", ..Default::default() };
        kvm.facts.snapshots = vec![snapshot("a"), snapshot("c"), snapshot("b")];
        let shown = |kvm: &Host| {
            let rows = backups(kvm);
            assert_eq!(rows.len(), 2);
            (rows[1].id.clone(), rows[1].on, rows[1].actions[0].text.clone(), rows[1].actions[0].id == rows[1].id)
        };
        assert_eq!(shown(&kvm), ("snapshot:c".into(), false, "Mount".into(), true));
        kvm.facts.snapshots[0].connected = true;
        assert_eq!(shown(&kvm), ("snapshot:a".into(), true, "Unmount".into(), true));
    }
}
