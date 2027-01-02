//! Where the sound of the machine comes from.


use super::{port::guarded, uplinks::uplinks};
use crate::{
    host::{Host, devices::{self, Kind}, view::{Row, first, texts}},
    ui::{Look, Sign},
};

pub const SOUND_VERSIONS: [&str; 2] = ["uac1", "uac2"];
/// Above this only the output in use is shown at first.
const FEW_OUTPUTS: usize = 3;

pub(super) fn sound(host: &Host) -> Vec<Row> {
    let facts = &host.facts;
    let card = devices::find(&facts.devices, Kind::Sound);
    let mut rows: Vec<_> = facts.outputs.iter().map(|o| {
        let used = card.is_none() && facts.output.streaming && (o.path == facts.output.device_path || !o.name.is_empty() && o.name == facts.output.device_name);
        let title = first(&[&o.description, &o.name, &o.path]);
        Row::device(Sign::Sound, format!("audio:{}", o.path), title).note(if o.path == title { "" } else { &o.path }).radio(used)
    }).collect();
    let all = rows.len();
    if all > FEW_OUTPUTS {
        let open = host.remembered("outputs") == 1;
        if !open {
            let used = rows.iter().position(|r| r.on).unwrap_or(0);
            rows = vec![rows.swap_remove(used)];
        }
        let title = if open { "Show fewer outputs".into() } else { format!("Show all {all} outputs") };
        rows.push(Row { on: open, ..Row::new(Look::More, "outputs", title) });
    }
    if facts.is_kvm() {
        let version = card.and_then(|d| SOUND_VERSIONS.iter().position(|v| *v == devices::variant(d))).unwrap_or_else(|| host.remembered("usbaudio"));
        let row = Row::device(Sign::Sound, "usbaudio", "USB Audio Codec").radio(card.is_some()).options(texts(&["UAC1", "UAC2"]), version);
        rows.push(guarded(facts, row, Kind::Sound, if version == 1 { "usbaudio_uac2" } else { "usbaudio_uac1" }));
    }
    rows.extend(uplinks(host));
    rows
}

#[cfg(test)]
mod tests {
    use usbridge_core::api::types::*;

    use super::*;
    use crate::{host::view::{sections, tests::host}, ui::HostPage};

    #[test]
    fn many_outputs_are_folded_to_the_one_in_use() {
        let mut pc = host("linux", Vec::new());
        pc.facts.outputs = ["a", "b", "c", "d"].map(|p| SystemDevice { path: p.into(), ..Default::default() }).into();
        (pc.facts.output.streaming, pc.facts.output.device_path) = (true, "c".into());
        let ids = |host: &Host| sections(host, HostPage::Overview)[1].rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&pc), ["audio:c", "outputs"]);
        pc.modes.insert("outputs".into(), 1);
        assert_eq!(ids(&pc).len(), 5);
    }
}
