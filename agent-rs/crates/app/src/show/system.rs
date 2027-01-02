//! What the system allows, and USB.

use slint::ComponentHandle;
use usbridge_agent_admin::types::*;

use super::{overview::permission_rows, parts::{list, row}};
use crate::{snapshot::Snapshot, ui::{self, AgentWindow, Row, Sign}, words::tr};

pub(super) fn usb(usb: &Usb) -> (Sign, String, String) {
    if !usb.consent_given {
        return (Sign::Off, tr!("Off").into(), tr!("Off. Devices of the client stay with the client.").into());
    }
    if !usb.broker_alive {
        let why = [&usb.broker_last_exit, &usb.broker_error].into_iter().find(|e| !e.is_empty()).map_or_else(|| tr!("Starts again every 15 seconds.").to_owned(), |e| tr!("Starts again every 15 seconds. It says: {}", e));
        return (Sign::Bad, tr!("Not running").into(), why);
    }
    if !usb.vhci_driver && usb.dongle.is_none() {
        let note = if cfg!(target_os = "macos") { tr!("macOS takes devices only through the USBridge dongle. Plug one in.") } else { tr!("The USB driver is missing.") };
        return (Sign::Attention, tr!("Almost ready").into(), note.into());
    }
    let devices = match usb.sessions.len() {
        0 => tr!("No devices now.").into(),
        1 => tr!("1 device is connected.").into(),
        n => tr!("{} devices are connected.", n),
    };
    (Sign::Good, tr!("Ready").into(), devices)
}

pub(super) fn system(window: &AgentWindow, s: &Snapshot) {
    let page = window.global::<ui::System>();
    page.set_permissions(list(permission_rows(s)));
    let (sign, title, note) = usb(&s.usb);
    page.set_usb(sign);
    page.set_usb_title(title.into());
    page.set_usb_note(note.into());
    let mut parts = Vec::new();
    if s.usb.consent_given {
        if !s.usb.vhci_driver && !cfg!(target_os = "macos") {
            parts.push(Row { action: tr!("Install").into(), ..row("driver", tr!("USB driver"), s.usb.driver_hint.as_str(), Sign::Attention) });
        }
        if cfg!(target_os = "linux") && !s.usb.attach_granted {
            parts.push(Row { action: tr!("Grant").into(), ..row("attach", tr!("Connecting devices"), tr!("Asks for the password each time until this is allowed once."), Sign::Attention) });
        }
        if let Some(dongle) = &s.usb.dongle {
            let good = dongle.error.is_empty();
            parts.push(row("", tr!("USBridge dongle"), if good { tr!("Firmware {}", dongle.firmware) } else { dongle.error.clone() }, if good { Sign::Good } else { Sign::Bad }));
        }
        if s.usb.broker_alive {
            let busy = s.usb.configured_port != 0 && s.usb.configured_port != s.usb.listen_port;
            let note = if busy { tr!("{}, as {} is taken", s.usb.listen_port, s.usb.configured_port) } else { s.usb.listen_port.to_string() };
            parts.push(row("", tr!("Port"), note, if busy { Sign::Attention } else { Sign::Good }));
        }
    }
    page.set_usb_parts(list(parts));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_says_what_is_missing() {
        let mut state = Usb::default();
        assert_eq!(usb(&state).0, Sign::Off);
        state.consent_given = true;
        state.broker_last_exit = "port taken".into();
        assert!(usb(&state).2.contains("port taken"));
        state.broker_alive = true;
        assert_eq!(usb(&state).0, Sign::Attention);
        state.vhci_driver = true;
        state.sessions = vec!["1-1".into()];
        assert_eq!((usb(&state).0, usb(&state).2.as_str()), (Sign::Good, "1 device is connected."));
    }
}
