//! Microphone, MIDI and cameras of this computer, for the machine.

use usbridge_stream::uplink::Takes;

use super::port::limited;
use crate::{
    host::{Host, devices::{self}, view::Row},
    session::uplink,
    ui::Sign,
};

/// The devices of this computer that the machine may be given.
pub(super) fn uplinks(host: &Host) -> Vec<Row> {
    let (facts, here) = (&host.facts, &host.here);
    let row = |sign, key: &str, title: String, needs: Takes| {
        let refusal = here.refusal(needs, facts.is_kvm());
        let row = Row::device(sign, format!("uplink:{key}"), title).switch(here.on.contains(key) && refusal.is_none());
        match refusal {
            Some(reason) => Row { warning: reason.into(), locked: true, ..row },
            None => limited(facts, row, uplink::kind(needs), devices::uplink_cost(&facts.devices, needs), ""),
        }
    };
    let (microphones, chosen) = here.microphones();
    let mut rows = Vec::new();
    if here.supported.contains(Takes::MICROPHONE) {
        rows.push(row(Sign::Mic, uplink::MICROPHONE, "Microphone → remote PC".into(), Takes::MICROPHONE).options(microphones, chosen));
    }
    rows.extend(here.inputs.midi.iter().map(|i| row(Sign::Music, &format!("{}{}", uplink::MIDI, i.id), format!("MIDI → remote PC: {}", i.name), Takes::MIDI)));
    rows.extend(here.inputs.cameras.iter().map(|i| row(Sign::Video, &format!("{}{}", uplink::CAMERA, i.id), format!("Camera → remote PC: {}", i.name), Takes::CAMERA)));
    rows
}

#[cfg(test)]
mod tests {
    use usbridge_stream::uplink::{Input, Inputs};

    use super::*;
    use crate::{host::{devices::Profile, view::{sections, tests::{host, row}, texts}}, session::uplink::Here, ui::HostPage};

    #[test]
    fn a_machine_is_given_this_computer_s_devices() {
        let input = |id: &str, name: &str| Input { id: id.into(), name: name.into() };
        let mut kvm = host("USBridge", Vec::new());
        assert!(!sections(&kvm, HostPage::Overview).iter().any(|s| s.rows.iter().any(|r| r.id.starts_with("uplink:"))), "not from a system without a capture");
        kvm.here = Here {
            supported: Takes::all(),
            inputs: Inputs { microphones: vec![input("m", "USB Audio Mic")], midi: vec![input("Keys#0", "Keys")], cameras: vec![input("c", "USB Camera")] },
            on: ["mic", "cam:c"].map(String::from).into(),
            ..Default::default()
        };
        let page = sections(&kvm, HostPage::Overview);
        let of = |id: &str| row(&page, id);
        assert_eq!([of("uplink:mic").title, of("uplink:midi:Keys#0").title, of("uplink:cam:c").title], ["Microphone → remote PC", "MIDI → remote PC: Keys", "Camera → remote PC: USB Camera"]);
        assert_eq!((of("uplink:mic").options, of("uplink:mic").choice), (texts(&["Auto", "USB Audio Mic"]), 0));
        assert_eq!([of("uplink:mic").on, of("uplink:midi:Keys#0").on, of("uplink:cam:c").on], [true, false, true]);

        kvm.here.takes = Some(Takes::MICROPHONE);
        let camera = row(&sections(&kvm, HostPage::Overview), "uplink:cam:c");
        assert!(camera.locked && !camera.on && !camera.warning.is_empty(), "it does not claim to send what the machine cannot take");
        kvm.here.takes = None;
        kvm.facts.identity.profile = Profile::KeyboardMouseSound.id().into();
        let page = sections(&kvm, HostPage::Overview);
        assert!(!row(&page, "uplink:mic").locked && row(&page, "uplink:midi:Keys#0").locked);
    }
}
