//! Disk images and the backup drive.

use usbridge_core::api::types::Device;

use super::{port::guarded, snapshots::snapshot};
use crate::{
    host::{Host, devices::{self, Kind}, view::{Action, Entry, Row, Section, size, texts}},
    session::images,
    ui::Sign,
};

pub const DRIVE_MODES: [&str; 2] = ["disk", "cdrom"];
/// What a KVM would have here, on a machine without one.
const NO_IMAGES: &str = "Virtual disks will appear here: the USB sticks and CD-ROMs that the KVM makes of image files.";
const ADD_IMAGES: &str = "Add an .iso or .img file. The KVM makes a USB stick or a CD-ROM of it, for example to install a system.";
const NO_BACKUPS: &str = "The backup flash drive will appear here. What is copied to it is kept in immutable snapshots.";

fn storage_of_a_kvm() -> Vec<Section> {
    vec![
        Section::new("", vec![Row::offer(), Row::hint("Boot the machine from an image, reinstall its system, or give it a backup folder, all over its USB port.")]),
        Section::new("Virtual Mass Storage & ISO Media", vec![Row::hint(NO_IMAGES)]),
        Section::new("Backups", vec![Row::hint(NO_BACKUPS)]),
    ]
}

/// An image as a drive of the machine, in the way it is connected, was chosen
/// to be, or goes by its name.
fn drive(host: &Host, id: String, name: &str, note: &str, device: Option<&Device>) -> Row {
    let by_name = usize::from(name.to_lowercase().ends_with(".iso"));
    let mode = device.and_then(|d| DRIVE_MODES.iter().position(|m| *m == d.drive_mode)).or_else(|| host.modes.get(&id).copied()).unwrap_or(by_name);
    let (sign, shape) = if mode == 1 { (Sign::Disc, "CD-ROM") } else { (Sign::Stick, "USB Stick") };
    Row::device(sign, id, name).note(format!("{note} · {shape}")).switch(device.is_some()).options(texts(&["USB Stick", "CD-ROM"]), mode)
}

/// Images of this computer, and those that other clients have connected.
fn images_of_clients(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    let there = || devices::connected(&facts.devices).filter(|d| images::is_from_client(d));
    let row = |name: &str, note: &str, device: Option<&Device>| drive(host, format!("image:{name}"), name, note, device);
    let mut rows: Vec<_> = host.images.iter().map(|image| {
        let device = there().find(|d| d.name == image.name);
        let mut row = row(&image.name, &format!("{} · On this computer", image.size.map_or_else(|| "No file".into(), size)), device);
        row.warning = match (image.size, device) {
            _ if !image.problem.is_empty() => image.problem.clone(),
            (None, _) => "The file is not where it was.".into(),
            (_, Some(_)) if !image.served => "It was not connected by this app as it runs now. Switch it off and on again if the machine cannot read it.".into(),
            _ => String::new(),
        };
        if let Some(copying) = &image.copying {
            let all = image.size.unwrap_or(copying.sent).max(1);
            let share = (copying.sent as f64 * 100.0 / all as f64).min(100.0) as f32;
            row = row.detail(format!("Copying to the KVM: {share:.0}% · {}/s", size(copying.speed))).menu([Entry::new("Stop copying").danger()]);
            row.share = Some(share);
        } else {
            let on_kvm = facts.drives.iter().any(|d| d.name == image.name);
            let copy = Entry { locked: on_kvm || image.size.is_none(), ..Entry::new(if on_kvm { "The KVM has a copy" } else { "Copy to the KVM" }) };
            row = row.menu([copy, Entry { locked: device.is_some(), ..Entry::new("Remove from the list").danger() }]);
        }
        let row = guarded(facts, row, Kind::Drive, "drive");
        if (image.size.is_none() || image.only_copied) && device.is_none() { row.locked(true) } else { row }
    }).collect();
    let others = there().filter(|d| host.images.iter().all(|i| i.name != d.name));
    rows.extend(others.map(|d| row(&d.name, "From another client", Some(d)).options(Vec::new(), 0)));
    rows
}

pub fn storage(host: &Host) -> Vec<Section> {
    let facts = &host.facts;
    if !facts.is_kvm() {
        return storage_of_a_kvm();
    }
    let (mut images, mut backups) = (Vec::new(), Vec::new());
    for file in &facts.drives {
        let shared = file.source_type == "mtp";
        let wanted = if shared { Kind::Mtp } else { Kind::Drive };
        let device = devices::connected(&facts.devices).find(|d| devices::kind(d) == wanted && !images::is_from_client(d) && d.name == file.name);
        let human = if file.size_human.is_empty() { size(file.size) } else { file.size_human.clone() };
        if shared {
            let count = facts.snapshots.len();
            let note = if file.name == "data" { format!("{count} snapshot{}", if count == 1 { "" } else { "s" }) } else { human };
            let row = Row::device(Sign::Folder, format!("mtp:{}", file.name), if file.name == "data" { "Backup Flash" } else { &file.name }).note(note).switch(device.is_some());
            backups.push(guarded(facts, row, wanted, "mtp"));
            continue;
        }
        let row = drive(host, format!("drive:{}", file.name), &file.name, &human, device);
        let row = if device.is_none() { row.menu([Entry::new("Delete…").danger()]) } else { row };
        images.push(guarded(facts, row, wanted, "drive"));
    }
    images.extend(images_of_clients(host));
    backups.extend(snapshot(facts));
    let list = if backups.is_empty() { Vec::new() } else { vec![Action::new("snapshots", "Snapshots")] };
    if images.is_empty() {
        images.push(Row::hint(if host.adds_images { ADD_IMAGES } else { NO_IMAGES }));
    }
    if backups.is_empty() {
        backups.push(Row::hint(NO_BACKUPS));
    }
    let card = &facts.card;
    let usage = (card.mounted && card.total_bytes > 0).then(|| (card.used_bytes as f32 * 100.0 / card.total_bytes as f32, share_of(card.used_bytes, card.total_bytes)));
    let add = if host.adds_images { vec![Action::new("add-image", "Add").strong()] } else { Vec::new() };
    vec![Section { actions: add, ..Section::new("Virtual Mass Storage & ISO Media", images) }, Section { usage, actions: list, ..Section::new("Backups", backups) }]
}

/// "0.1 / 2.9 GB"
fn share_of(used: u64, all: u64) -> String {
    let (part, whole) = (size(used), size(all));
    match (part.split_once(' '), whole.split_once(' ')) {
        (Some((number, unit)), Some((_, same))) if unit == same => format!("{number} / {whole}"),
        _ => format!("{part} / {whole}"),
    }
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use super::*;
    use crate::{host::view::{sections, tests::{device, host, row}}, ui::HostPage};

    #[test]
    fn images_keep_the_way_they_were_connected() {
        let mut kvm = host("USBridge", vec![Device { drive_mode: "disk".into(), ..device("local", "a.iso") }]);
        let file = |name: &str, kind: &str| Drive { name: name.into(), source_type: kind.into(), size: 3 << 30, ..Default::default() };
        kvm.facts.drives = vec![file("a.iso", "images"), file("b.iso", "images"), file("c.img", "images"), file("data", "mtp")];
        kvm.modes.insert("drive:c.img".into(), 1);
        let page = sections(&kvm, HostPage::Storage);
        let modes = ["a.iso", "b.iso", "c.img"].map(|n| row(&page, &format!("drive:{n}")).choice);
        assert_eq!(modes, [0, 1, 1], "as connected, by its name, as chosen");
        assert!(row(&page, "drive:a.iso").on && row(&page, "drive:a.iso").menu.is_empty(), "one in use cannot be deleted");
        assert_eq!((row(&page, "mtp:data").title.as_str(), row(&page, "drive:b.iso").note.as_str()), ("Backup Flash", "3.0 GB · CD-ROM"));
    }

    #[test]
    fn images_of_this_computer_can_be_given_to_a_kvm() {
        let image = |name: &str, size| images::Shown { name: name.into(), size, ..Default::default() };
        let mut kvm = host("USBridge", vec![Device { name: "a.iso".into(), drive_mode: "cdrom".into(), ..device("nbd", "a.iso") }, device("nbd", "other.img")]);
        assert!(sections(&kvm, HostPage::Storage)[0].actions.is_empty(), "nothing to choose files with");
        kvm.adds_images = true;
        kvm.images = vec![images::Shown { served: true, ..image("a.iso", Some(3 << 30)) }, image("b.img", Some(4 << 30)), image("c.iso", None)];
        kvm.facts.drives = vec![Drive { name: "a.iso".into(), source_type: "images".into(), size: 3 << 30, ..Default::default() }];
        let page = sections(&kvm, HostPage::Storage);
        assert_eq!(page[0].actions[0].id, "add-image");
        assert!(!row(&page, "drive:a.iso").on, "the KVM's own file of that name");
        let used = row(&page, "image:a.iso");
        assert!(used.on && used.warning.is_empty() && used.menu.iter().all(|e| e.locked));
        assert_eq!((row(&page, "image:b.img").note.as_str(), row(&page, "image:b.img").choice), ("4.0 GB · On this computer · USB Stick", 0));
        assert!(row(&page, "image:c.iso").locked && !row(&page, "image:c.iso").warning.is_empty());
        assert!(row(&page, "image:other.img").on && row(&page, "image:other.img").note.starts_with("From another client"));

        kvm.images[1].copying = Some(crate::session::images::Copying { sent: 1 << 30, speed: 30 << 20 });
        kvm.images[0].served = false;
        let page = sections(&kvm, HostPage::Storage);
        assert_eq!((row(&page, "image:b.img").detail.as_str(), row(&page, "image:b.img").menu.len()), ("Copying to the KVM: 25% · 30.0 MB/s", 1));
        assert!(!row(&page, "image:a.iso").warning.is_empty());
    }
}
