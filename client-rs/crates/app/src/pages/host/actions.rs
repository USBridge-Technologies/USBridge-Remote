//! What the switches, lists and menus of the rows do.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::api::types::DeviceStart;

use super::{events, form::ask, gamepad, network, page::{show, show_uplinks, show_usb, visit}, profile, screens, sound, storage, work::{change, failed, same, work}};
use crate::{
    app::{App, lock},
    host::{Host as State, devices::{self, Kind, Profile}, forms::Act, view::{self}},
    pages::{on, open_dialog, snapshots},
    session::{images, pads, uplink, usb},
    ui::{AppWindow, Dialog, Host},
};

pub(super) fn chosen_in(host: &State, id: &str) -> usize {
    host.shown.iter().flat_map(|s| &s.rows).find(|r| r.id == id).map_or(0, |r| r.choice)
}

fn chosen(app: &App, id: &str) -> usize {
    chosen_in(&lock(&app.host), id)
}

/// The request for a device row, connected in the way numbered `choice`.
fn device(id: &str, choice: usize) -> Option<(Kind, DeviceStart)> {
    let at = |all: [&'static str; 2]| all[choice.min(1)];
    Some(match id.split_once(':').unwrap_or((id, "")) {
        ("keyboard", _) => (Kind::Keyboard, devices::keyboard()),
        ("mouse", _) => (Kind::Mouse, devices::mouse(choice == 1)),
        ("network", _) => (Kind::Network, devices::network(view::network_mode(choice))),
        ("drive", name) => (Kind::Drive, devices::drive(name, at(view::DRIVE_MODES))),
        ("mtp" | "snapshot", name) => (Kind::Mtp, devices::mtp(name)),
        _ => return None,
    })
}

/// A switch, a radio button or a button was used.
fn activate(app: &Arc<App>, window: &AppWindow, id: &str) {
    let on = lock(&app.host).shown.iter().flat_map(|s| &s.rows).any(|r| r.id == id && r.on);
    let choice = chosen(app, id);
    if let Some(pad) = id.strip_prefix("pad:") {
        return gamepad::switch_pad(app, window, pad, choice, !on);
    }
    if let Some((kind, start)) = device(id, choice) {
        if !on && matches!(kind, Kind::Keyboard | Kind::Mouse) && pads::has_lone_pad(&lock(&app.host).facts.devices) {
            return ask(app, window, Act::Instead(start));
        }
        let name = start.server.clone();
        let what = match (id.starts_with("snapshot:"), on) {
            (true, true) => "Unmounted a snapshot",
            (true, false) => "Mounted a snapshot",
            (_, true) => "Disconnected a device",
            (_, false) => "Connected a device",
        };
        return change(app, window, what, same(kind, name), (!on).then_some(start));
    }
    let act = match id.split_once(':').unwrap_or((id, "")) {
        ("monitor", path) => return screens::select_monitor(app, window, path),
        ("audio", path) => return sound::select_output(app, window, path),
        ("usbaudio", _) => return sound::use_sound_card(app, window, choice),
        ("uplink", key) => {
            uplink::toggle(app, key);
            return show_uplinks(app, window);
        }
        ("usb", id) => {
            usb::toggle(app, id);
            return show_usb(app, window);
        }
        ("image", name) => return storage::switch_image(app, window, name, choice, !on),
        ("add-image", _) => return images::choose(app, window),
        ("driver-info", _) => return open_dialog(window, Dialog::UsbDriver),
        ("outputs" | "devices", _) => {
            lock(&app.host).modes.insert(id.to_owned(), usize::from(!on));
            return show(app, window);
        }
        ("snapshots", _) => return snapshots::open(app, window),
        ("export-events", _) => return events::export_events(app, window),
        ("refresh", _) => return visit(app, window, window.global::<Host>().get_page()),
        ("install-driver", _) => return work(app, window, "Installed the USB driver", |agent| async move { agent.install_passthrough().await.map_err(failed) }),
        ("scan", _) => return network::scan(app, window),
        ("update", _) => return work(app, window, "Checked the KVM for updates", |agent| async move { agent.check_update().await.map_err(failed) }),
        ("commit", _) => return work(app, window, "Committed the KVM's update", |agent| async move { agent.commit_update().await.map_err(failed) }),
        ("profile", id) => Act::Profile(Profile::of(id)),
        ("add-display", _) => Act::AddDisplay,
        ("apply-address", which) => return network::apply_address(app, window, which),
        ("join", _) => return network::join(app, window),
        ("tailscale-in", _) => return network::sign_in(app, window),
        ("timing", _) => return storage::save_timing(app, window),
        ("tailscale-out", _) => Act::TailscaleOut,
        ("format", _) => Act::Format,
        ("reboot", _) => Act::Reboot,
        _ => return,
    };
    ask(app, window, act);
}

/// Another way for a row was picked from its list.
fn choose(app: &Arc<App>, window: &AppWindow, id: &str, index: usize) {
    let (on, facts) = {
        let mut host = lock(&app.host);
        host.modes.insert(id.to_owned(), index);
        (host.shown.iter().flat_map(|s| &s.rows).any(|r| r.id == id && r.on), host.facts.clone())
    };
    match id.split_once(':').unwrap_or((id, "")) {
        ("identity", _) => profile::choose_identity(app, window, &facts, index),
        ("edid", _) => profile::choose_edid(app, window, &facts, index),
        ("speed", key) => {
            let Some(step) = facts.power.rows.iter().find(|r| r.key == key).and_then(|r| r.steps.get(index)) else { return };
            let (key, value) = (key.to_owned(), step.value);
            work(app, window, "Changed the KVM's performance", move |agent| async move { agent.set_power_setting(&key, value).await.map_err(failed) });
        }
        // Going back to the full profile needs no further choice.
        ("emulation", _) if index == 0 && facts.profile() != Profile::Full => ask(app, window, Act::Profile(Profile::Full)),
        ("usbaudio", _) if on => sound::use_sound_card(app, window, index),
        ("uplink", _) => {
            uplink::choose_microphone(app, index);
            show_uplinks(app, window);
        }
        ("pad", pad) if on => gamepad::switch_pad(app, window, pad, index, true),
        ("image", name) if on => storage::switch_image(app, window, name, index, true),
        _ if on => {
            if let Some((kind, start)) = device(id, index) {
                let name = start.server.clone();
                change(app, window, "Changed how a device is connected", same(kind, name), Some(start));
            }
        }
        // Used once it is switched on.
        _ => show(app, window),
    }
}

/// An entry of a row's menu.
fn pick(app: &Arc<App>, window: &AppWindow, id: &str, index: usize) {
    match id.split_once(':').unwrap_or((id, "")) {
        ("monitor", path) => screens::pick(app, window, path, index),
        ("drive", name) => ask(app, window, Act::DeleteImage(name.into())),
        ("image", name) => storage::pick_image(app, window, name, index),
        ("wifi", _) => work(app, window, "Disconnected the KVM from Wi-Fi", move |agent| async move { agent.leave_wifi(index == 1).await.map_err(failed) }),
        _ => {}
    }
}

pub(super) fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Host, on_activate, |app, w, id| activate(app, w, &id));
    on!(app, window, Host, on_choose, |app, w, id, index| choose(app, w, &id, index.max(0) as usize));
    on!(app, window, Host, on_pick, |app, w, id, index| pick(app, w, &id, index.max(0) as usize));
}

#[cfg(test)]
mod tests {
    use std::{rc::Rc, time::Duration};

    use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
    use slint::{LogicalSize, platform::{PointerEventButton, WindowEvent}};
    use usbridge_core::{logs::LogBuffer, storage::Storage};

    use super::*;
    use crate::ui::{HostPage, Session, SessionPhase};

    #[test]
    fn a_drive_can_be_connected_in_another_way() {
        i_slint_backend_testing::init_no_event_loop();
        usbridge_core::init_tls();
        let data = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let window = AppWindow::new().unwrap();
        window.window().set_size(LogicalSize::new(1280.0, 800.0));
        let app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
        window.global::<Session>().set_phase(SessionPhase::Live);
        window.global::<Host>().set_page(HostPage::Storage);
        {
            let mut host = lock(&app.host);
            host.facts.devices.agent_os = "usbridge".into();
            host.images = ["one.iso", "two.iso"].map(|name| images::Shown { name: name.into(), size: Some(1 << 30), ..Default::default() }).into();
        }
        show(&app, &window);
        let wait = || mock_elapsed_time(Duration::from_millis(300));
        wait();
        let buttons = |label: &str| ElementHandle::find_by_accessible_label(&window, label).filter(|e| e.accessible_role() == Some(AccessibleRole::Button)).collect::<Vec<_>>();
        let click = |x: f32, y: f32| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            for event in [WindowEvent::PointerMoved { position }, WindowEvent::PointerPressed { position, button }, WindowEvent::PointerReleased { position, button }] {
                window.window().dispatch_event(event);
            }
            wait();
        };
        assert_eq!(buttons("CD-ROM").len(), 2);
        // Places in a menu are counted from its own corner.
        let list = buttons("CD-ROM").remove(1);
        let (at, size) = (list.absolute_position(), list.size());
        click(at.x + 10.0, at.y + 10.0);
        let entry = buttons("USB Stick").pop().expect("the menu is open");
        let place = entry.absolute_position();
        click(at.x + place.x + 10.0, at.y + size.height + 6.0 + place.y + 10.0);
        assert_eq!(chosen(&app, "image:two.iso"), 0);
        assert_eq!((buttons("CD-ROM").len(), buttons("USB Stick").len()), (1, 1), "and it shows");

        let picked = Rc::new(std::cell::RefCell::new(None));
        let heard = picked.clone();
        window.global::<Host>().on_pick(move |id, index| *heard.borrow_mut() = Some((id.to_string(), index)));
        let more = buttons("More").pop().unwrap();
        let (at, size) = (more.absolute_position(), more.size());
        click(at.x + 10.0, at.y + 10.0);
        let entry = buttons("Remove from the list").pop().expect("the menu is open");
        let place = entry.absolute_position();
        click(at.x + size.width - 240.0 + place.x + 10.0, at.y + size.height + 4.0 + place.y + 10.0);
        assert_eq!(picked.take(), Some(("image:two.iso".to_owned(), 1)));
    }
}
