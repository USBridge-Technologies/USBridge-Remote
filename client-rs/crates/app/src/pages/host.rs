//! The pages about the machine itself: its devices, and a KVM's settings.

use std::{rc::Rc, sync::Arc, time::Duration};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use usbridge_core::{activity::{Category, Entry}, api::{AgentClient, ApiError, Capability, types::{Device, DeviceStart, Interface, PanelButton, SnapshotTiming}}};

use super::on;
use crate::{
    app::{App, lock},
    platform,
    session::{images, pads, uplink, usb},
    host::{Facts, Host as State, devices::{self, Kind, Profile}, forms::{self, Act, Form, Input}, view::{self, MonitorAct}},
    model,
    ui::{AppWindow, Asked, Dialog, Host, HostAction, HostEntry, HostField, HostPage, HostPort, HostRow, HostSection, HostTag, HostUse, Shell},
};

/// Until the KVM's system has noticed a sound card connected anew.
const SOUND_CARD: Duration = Duration::from_millis(400);

fn texts(all: &[String]) -> ModelRc<SharedString> {
    if all.is_empty() { ModelRc::default() } else { ModelRc::new(VecModel::from(all.iter().map(SharedString::from).collect::<Vec<_>>())) }
}

fn failed(error: ApiError) -> String {
    error.to_string()
}

pub(super) fn agent(app: &App) -> Option<AgentClient> {
    app.remote.target()?.agent.clone()
}

/// A session with a machine begins.
pub fn meet(app: &Arc<App>, window: &AppWindow) {
    *lock(&app.host) = State::default();
    let global = window.global::<Host>();
    global.set_page(HostPage::Control);
    global.set_kvm(false);
    let agent = agent(app);
    global.set_available(agent.is_some());
    let Some(agent) = agent else { return };
    let (app, key) = (app.clone(), lock(&app.opened).as_ref().map(|c| c.sync_key()));
    app.runtime.clone().spawn(async move {
        let Ok(info) = agent.device_info().await else { return };
        app.on_ui(move |app, window| {
            let kvm = devices::is_kvm(&info);
            window.global::<Host>().set_kvm(kvm);
            super::session::show_bar(&app.settings().toolbar, window);
            if kvm {
                super::kvm::meet(app, agent.clone());
                super::scripts::meet(app, agent);
            }
            if key.is_some_and(|key| app.sync.book.identify(&key, &info.agent_os, &info.agent_protocol)) {
                super::machines::changed(app, window);
            }
        });
    });
}

/// The session is over.
pub fn leave(app: &App, window: &AppWindow) {
    super::scripts::leave(app, window);
    super::kvm::leave(app, window);
    super::snapshots::leave(app, window);
    let global = window.global::<Host>();
    global.set_page(HostPage::Control);
    global.set_drawer(false);
    global.set_available(false);
    global.set_port(HostPort::default());
    let mut host = lock(&app.host);
    // A higher count ends the reading.
    *host = State { visit: host.visit + 1, ..Default::default() };
}

/// Opens a page and keeps it up to date until another one is.
fn visit(app: &Arc<App>, window: &AppWindow, page: HostPage) {
    let global = window.global::<Host>();
    let visit = {
        let mut host = lock(&app.host);
        host.visit += 1;
        if global.get_page() != page {
            (host.facts, host.shown, host.typing) = Default::default();
            global.set_sections(ModelRc::default());
            global.set_problem(SharedString::default());
            global.set_loading(!matches!(page, HostPage::Control | HostPage::Benchmark));
        }
        host.visit
    };
    global.set_page(page);
    let Some(agent) = agent(app).filter(|_| !matches!(page, HostPage::Control | HostPage::Benchmark)) else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        while lock(&app.host).visit == visit {
            let with_uplinks = async {
                match page {
                    HostPage::Overview => drop(tokio::join!(uplink::look(&app), pads::look(&app), usb::look(&app))),
                    HostPage::Usb => usb::look(&app).await,
                    HostPage::Storage => images::look(&app).await,
                    _ => {}
                }
            };
            let (facts, ()) = tokio::join!(Facts::load(&agent, page), with_uplinks);
            let wait = facts.as_ref().map_or(Duration::from_secs(5), Facts::poll);
            let takes_images = agent.can(Capability::Disks);
            app.on_ui(move |app, window| {
                if lock(&app.host).visit != visit {
                    return;
                }
                let global = window.global::<Host>();
                match facts {
                    Ok(facts) => {
                        if global.get_loading() {
                            global.set_problem(SharedString::default());
                        }
                        if page == HostPage::Overview {
                            uplink::set_profile(app, facts.profile());
                            pads::follow(app, &facts.devices);
                        }
                        {
                            let mut host = lock(&app.host);
                            (host.facts, host.here, host.usb) = (facts, uplink::here(app), usb::here(app));
                            let found: Vec<_> = host.usb.iter().map(|(found, _)| found.clone()).collect();
                            host.images = images::here(app);
                            host.adds_images = platform::PICKS_FILES && takes_images;
                            host.pads = pads::named(pads::found(app), &found);
                        }
                        show(app, window);
                    }
                    // What was read before stays on screen.
                    Err(error) => global.set_problem(error.to_string().into()),
                }
                global.set_loading(false);
            });
            tokio::time::sleep(wait).await;
        }
    });
}

fn list<T: Clone + 'static, S>(all: &[S], make: impl Fn(&S) -> T) -> ModelRc<T> {
    if all.is_empty() { ModelRc::default() } else { Rc::new(VecModel::from(all.iter().map(make).collect::<Vec<_>>())).into() }
}

fn drawn_actions(all: &[view::Action]) -> ModelRc<HostAction> {
    list(all, |a| HostAction { id: a.id.as_str().into(), text: a.text.as_str().into(), strong: a.strong, danger: a.danger, locked: a.locked, explains: a.explains })
}

fn drawn_entry(e: &view::Entry) -> HostEntry {
    HostEntry { text: e.text.as_str().into(), sign: e.sign, switchable: e.switch.is_some(), checked: e.switch == Some(true), danger: e.danger, locked: e.locked }
}

fn drawn_row(r: &view::Row) -> HostRow {
    HostRow {
        id: r.id.as_str().into(),
        look: r.look,
        sign: r.sign,
        title: r.title.as_str().into(),
        note: r.note.as_str().into(),
        detail: r.detail.as_str().into(),
        example: r.example,
        warning: r.warning.as_str().into(),
        tags: list(&r.tags, |t| HostTag { text: t.text.as_str().into(), lit: t.lit, outgoing: t.outgoing }),
        control: r.control,
        on: r.on,
        locked: r.locked,
        asked: r.asked,
        value: r.value.as_str().into(),
        unit: r.unit.as_str().into(),
        options: texts(&r.options),
        choice: r.choice as i32,
        actions: drawn_actions(&r.actions),
        menu: list(&r.menu, drawn_entry),
        metered: r.share.is_some(),
        share: r.share.unwrap_or_default(),
        level: r.level,
    }
}

fn drawn_section(s: &view::Section, rows: ModelRc<HostRow>) -> HostSection {
    let picker = s.picker.clone().unwrap_or_default();
    let (share, usage) = s.usage.clone().unwrap_or_default();
    HostSection {
        title: s.title.as_str().into(),
        count: s.count.as_str().into(),
        picker: picker.id.as_str().into(),
        options: texts(&picker.options),
        choice: picker.choice as i32,
        locked: picker.locked,
        actions: drawn_actions(&s.actions),
        usage: usage.as_str().into(),
        share,
        folds: s.folds,
        rows,
    }
}

/// Puts `sections` on the page. Rows that are still about the same things are
/// kept: drawn anew, they would close an open menu or drop what is typed.
pub fn fill(window: &AppWindow, before: &[view::Section], sections: &[view::Section]) {
    let global = window.global::<Host>();
    let about = |all: &[view::Section]| all.iter().map(|s| (s.title.clone(), s.rows.iter().map(|r| (r.id.clone(), r.look)).collect::<Vec<_>>())).collect::<Vec<_>>();
    let shown = global.get_sections();
    if before.is_empty() || shown.row_count() != sections.len() || about(before) != about(sections) {
        return global.set_sections(list(sections, |s| drawn_section(s, list(&s.rows, drawn_row))));
    }
    for (index, (old, new)) in before.iter().zip(sections).enumerate() {
        let Some(rows) = shown.row_data(index).map(|s| s.rows) else { continue };
        for (index, _) in old.rows.iter().zip(&new.rows).enumerate().filter(|(_, (old, new))| old != new) {
            rows.set_row_data(index, drawn_row(&new.rows[index]));
        }
        if (&old.count, &old.picker, &old.actions, &old.usage) != (&new.count, &new.picker, &new.actions, &new.usage) {
            shown.set_row_data(index, drawn_section(new, rows));
        }
    }
}

fn show(app: &App, window: &AppWindow) {
    let global = window.global::<Host>();
    let mut host = lock(&app.host);
    let sections = view::sections(&host, global.get_page());
    fill(window, &host.shown, &sections);
    host.shown = sections;
    if let Some(port) = view::port(&host.facts) {
        let port = HostPort {
            known: true,
            in_used: port.used.input as i32,
            in_all: port.budget.input as i32,
            out_used: port.used.output as i32,
            out_all: port.budget.output as i32,
            users: list(&port.users, |(name, (input, output))| HostUse { name: name.as_str().into(), share: input.as_str().into(), share_out: output.as_str().into() }),
        };
        global.set_port(port);
    }
}

/// The devices of this computer that the machine is given have changed.
pub fn show_uplinks(app: &Arc<App>, window: &AppWindow) {
    let here = uplink::here(app);
    if std::mem::replace(&mut lock(&app.host).here, here.clone()) != here && window.global::<Host>().get_page() == HostPage::Overview && !window.global::<Host>().get_loading() {
        show(app, window);
    }
}

/// Something about the disk images of this computer is new.
pub fn show_images(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    let here = images::here(app);
    let old = std::mem::replace(&mut lock(&app.host).images, here.clone());
    if old != here && global.get_page() == HostPage::Storage && !global.get_loading() {
        show(app, window);
    }
}

/// One was copied to the KVM, or not.
pub fn copied(app: &Arc<App>, window: &AppWindow) {
    show_images(app, window);
    if window.global::<Host>().get_page() == HostPage::Storage {
        visit(app, window, HostPage::Storage);
    }
}

/// Saves what the KVM has noted, more of it than the page shows.
fn export_events(app: &Arc<App>, window: &AppWindow) {
    const MOST: u32 = 1000;
    let Some(agent) = agent(app) else { return };
    let global = window.global::<Host>();
    global.set_busy(true);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let events = agent.events(MOST).await;
        app.on_ui(move |app, window| {
            window.global::<Host>().set_busy(false);
            match events {
                Ok(events) => super::export(app, "usbridge-kvm", "log", view::events_text(&events)),
                Err(error) => app.notify(format!("The KVM did not send its log: {error}")),
            }
        });
    });
}

fn switch_image(app: &Arc<App>, window: &AppWindow, name: &str, mode: usize, on: bool) {
    let (this, name) = (app.clone(), name.to_owned());
    work(app, window, if on { "Connected a disk image" } else { "Disconnected a disk image" }, move |agent| async move {
        if on { images::connect(&this, &agent, &name, view::DRIVE_MODES[mode.min(1)]).await } else { images::disconnect(&this, &agent, &name).await }
    });
}

/// A USB device of this computer has come further on its way.
pub fn show_usb(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    let here = usb::here(app);
    let old = std::mem::replace(&mut lock(&app.host).usb, here.clone());
    if old != here && matches!(global.get_page(), HostPage::Overview | HostPage::Usb) && !global.get_loading() {
        show(app, window);
    }
}

/// What was typed has been used, or is not wanted any more.
fn forget_typing(app: &App, window: &AppWindow) {
    let mut host = lock(&app.host);
    if !host.typing.is_empty() {
        host.typing.clear();
        // The boxes are drawn anew, too.
        host.shown.clear();
        window.global::<Host>().set_sections(ModelRc::default());
    }
}

/// Does something with the machine, and reads the page again.
fn work<F: Future<Output = Result<(), String>> + Send + 'static>(app: &Arc<App>, window: &AppWindow, what: &str, work: impl FnOnce(AgentClient) -> F) {
    let global = window.global::<Host>();
    let Some(agent) = agent(app).filter(|_| !global.get_busy()) else { return };
    global.set_busy(true);
    global.set_problem(SharedString::default());
    let (app, what, work) = (app.clone(), what.to_owned(), work(agent));
    app.runtime.clone().spawn(async move {
        let result = work.await;
        app.on_ui(move |app, window| {
            let global = window.global::<Host>();
            global.set_busy(false);
            match result {
                Ok(()) => {
                    forget_typing(app, window);
                    app.record(Entry::user(Category::Settings, what, window.global::<crate::ui::Session>().get_machine().as_str()));
                }
                Err(error) => global.set_problem(error.into()),
            }
            visit(app, window, global.get_page());
        });
    });
}

/// Disconnects what `leaves` names and connects `comes`.
fn change(app: &Arc<App>, window: &AppWindow, what: &str, leaves: impl Fn(&Device) -> bool + Send + 'static, comes: Option<DeviceStart>) {
    work(app, window, what, |agent| async move { exchange(&agent, leaves, comes).await });
}

pub(super) async fn exchange(agent: &AgentClient, leaves: impl Fn(&Device) -> bool, comes: Option<DeviceStart>) -> Result<(), String> {
    // Fresh: another client may have changed them.
    let info = agent.device_info().await.map_err(failed)?;
    let goes = comes.is_none();
    let left = devices::apply(agent, devices::change(&info, &leaves, comes)?).await.map_err(failed)?;
    if goes && devices::connected(&left).any(leaves) {
        return Err("The machine left the device connected.".into());
    }
    Ok(())
}

fn chosen_in(host: &State, id: &str) -> usize {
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

/// Gives the machine a gamepad of this computer, or takes it back.
fn switch_pad(app: &Arc<App>, window: &AppWindow, id: &str, mode: usize, on: bool) {
    let all = lock(&app.host).pads.clone();
    let Some(place) = all.iter().position(|p| p.id == id) else { return };
    let start = {
        let host = lock(&app.host);
        let info = &host.facts.devices;
        let start = pads::start(&all[place], info, mode);
        let held = [Kind::Keyboard, Kind::Mouse].into_iter().any(|k| devices::find(info, k).is_some());
        if on && pads::is_alone(&start) && held {
            drop(host);
            return ask(app, window, Act::Instead(start));
        }
        start
    };
    work(app, window, if on { "Connected a gamepad" } else { "Disconnected a gamepad" }, |agent| async move {
        let info = agent.device_info().await.map_err(failed)?;
        let old = pads::matched(&all, &info)[place];
        // A KVM of its own ways has room for one.
        let single = on && pads::modes(&info).len() == pads::OWN.len();
        let leaves = |d: &Device| old.is_some_and(|old| std::ptr::eq(old, d)) || single && devices::kind(d) == Kind::Gamepad;
        let change = devices::change(&info, leaves, on.then_some(start))?;
        devices::apply(&agent, change).await.map(drop).map_err(failed)
    });
}

/// A switch, a radio button or a button was used.
fn activate(app: &Arc<App>, window: &AppWindow, id: &str) {
    let on = lock(&app.host).shown.iter().flat_map(|s| &s.rows).any(|r| r.id == id && r.on);
    let choice = chosen(app, id);
    if let Some(pad) = id.strip_prefix("pad:") {
        return switch_pad(app, window, pad, choice, !on);
    }
    if let Some((kind, start)) = device(id, choice) {
        if !on && matches!(kind, Kind::Keyboard | Kind::Mouse) && pads::has_lone_pad(&lock(&app.host).facts.devices) {
            return ask(app, window, Act::Instead(start));
        }
        let name = start.server.clone();
        // One keyboard, one shared folder, but any number of images.
        let same = move |d: &Device| devices::kind(d) == kind && (kind != Kind::Drive || d.name == name);
        let what = match (id.starts_with("snapshot:"), on) {
            (true, true) => "Unmounted a snapshot",
            (true, false) => "Mounted a snapshot",
            (_, true) => "Disconnected a device",
            (_, false) => "Connected a device",
        };
        return change(app, window, what, same, (!on).then_some(start));
    }
    let act = match id.split_once(':').unwrap_or((id, "")) {
        ("monitor", path) => {
            let path = path.to_owned();
            return work(app, window, "Changed the streamed screen", {
                let app = app.clone();
                |agent| async move {
                    agent.select_monitor(&path).await.map_err(failed)?;
                    app.on_ui(super::session::start_over);
                    Ok(())
                }
            });
        }
        ("audio", path) => {
            let path = path.to_owned();
            return work(app, window, "Changed the sound output", |agent| async move {
                let info = agent.device_info().await.map_err(failed)?;
                let without = devices::change(&info, |d| devices::kind(d) == Kind::Sound, None)?;
                devices::apply(&agent, without).await.map_err(failed)?;
                agent.select_audio(&path).await.map_err(failed)
            });
        }
        ("usbaudio", _) => return use_sound_card(app, window, choice),
        ("uplink", key) => {
            uplink::toggle(app, key);
            return show_uplinks(app, window);
        }
        ("usb", id) => {
            usb::toggle(app, id);
            return show_usb(app, window);
        }
        ("image", name) => return switch_image(app, window, name, choice, !on),
        ("add-image", _) => return images::choose(app, window),
        ("driver-info", _) => return super::open_dialog(window, Dialog::UsbDriver),
        ("outputs" | "devices", _) => {
            lock(&app.host).modes.insert(id.to_owned(), usize::from(!on));
            return show(app, window);
        }
        ("snapshots", _) => return super::snapshots::open(app, window),
        ("export-events", _) => return export_events(app, window),
        ("refresh", _) => return visit(app, window, window.global::<Host>().get_page()),
        ("install-driver", _) => return work(app, window, "Installed the USB driver", |agent| async move { agent.install_passthrough().await.map_err(failed) }),
        ("scan", _) => {
            let app = app.clone();
            return work(&app.clone(), window, "Scanned for Wi-Fi networks", |agent| async move {
                let found = agent.scan_wifi().await.map_err(failed)?;
                lock(&app.host).networks = found;
                Ok(())
            });
        }
        ("update", _) => return work(app, window, "Checked the KVM for updates", |agent| async move { agent.check_update().await.map_err(failed) }),
        ("commit", _) => return work(app, window, "Committed the KVM's update", |agent| async move { agent.commit_update().await.map_err(failed) }),
        ("profile", id) => Act::Profile(Profile::of(id)),
        ("add-display", _) => Act::AddDisplay,
        ("apply-address", which) => {
            let (interface, config) = {
                let host = lock(&app.host);
                let network = &host.facts.network;
                let (interface, set) = if which == "wifi" { (Interface::Wifi, &network.wifi.config) } else { (Interface::Ethernet, &network.ethernet.config) };
                (interface, view::address_of(&host, &format!("address:{which}"), set))
            };
            if let Err(problem) = forms::check_address(&config) {
                return window.global::<Host>().set_problem(problem.into());
            }
            Act::Address(interface, config)
        }
        ("join", _) => return join(app, window),
        ("tailscale-in", _) => return sign_in(app, window),
        ("timing", _) => return save_timing(app, window),
        ("tailscale-out", _) => Act::TailscaleOut,
        ("format", _) => Act::Format,
        ("reboot", _) => Act::Reboot,
        _ => return,
    };
    ask(app, window, act);
}

fn join(app: &Arc<App>, window: &AppWindow) {
    let (network, password) = {
        let host = lock(&app.host);
        let network = view::networks(&host).into_iter().nth(chosen_in(&host, "wifi"));
        (network, host.typed("wifi-password").unwrap_or_default().to_owned())
    };
    let Some(network) = network else { return };
    work(app, window, "Connected the KVM to Wi-Fi", |agent| async move { agent.join_wifi(&network.ssid, &password).await.map_err(failed) });
    lock(&app.host).modes.remove("wifi");
}

fn sign_in(app: &Arc<App>, window: &AppWindow) {
    let key = lock(&app.host).typed("auth-key").unwrap_or_default().trim().to_owned();
    let to = app.clone();
    work(app, window, "Signed the KVM in to Tailscale", |agent| async move {
        let status = agent.tailscale_sign_in(&key).await.map_err(failed)?;
        // Without a key the user signs in on a page.
        if !status.logged_in && !status.auth_url.is_empty() {
            to.on_ui(move |app, _| super::open_url(app, &status.auth_url));
        }
        Ok(())
    });
}

fn save_timing(app: &Arc<App>, window: &AppWindow) {
    let timing = {
        let host = lock(&app.host);
        let now = &host.facts.card.snapshots;
        let number = |id: &str, name: &str, now: u32| match host.typed(id) {
            None => Ok(now),
            Some(text) => text.trim().parse().ok().filter(|n| *n > 0).ok_or_else(|| format!("{name}: enter a number above zero.")),
        };
        number("quiet", "Idle delay", now.quiet_period_sec).and_then(|quiet| {
            let minutes: u32 = number("interval", "Max interval", now.max_snapshot_interval_sec / 60)?;
            Ok(SnapshotTiming { quiet_period_sec: quiet, max_snapshot_interval_sec: minutes.saturating_mul(60), ..now.clone() })
        })
    };
    match timing {
        Ok(timing) => work(app, window, "Changed when snapshots are taken", |agent| async move { agent.set_snapshot_timing(&timing).await.map_err(failed) }),
        Err(problem) => window.global::<Host>().set_problem(problem.into()),
    }
}

fn open_power(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    global.set_power_light(SharedString::default());
    global.set_power_reset(false);
    global.set_power_seconds(0);
    super::open_dialog(window, Dialog::Power);
    let Some(agent) = agent(app) else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let Ok(leds) = agent.leds().await else { return };
        app.on_ui(move |_, window| window.global::<Host>().set_power_light(if leds.power { "The machine's power light is on." } else { "The machine's power light is off." }.into()));
    });
}

fn press_power(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    let Some(agent) = agent(app) else { return };
    let (button, what) = if global.get_power_reset() { (PanelButton::Reset, "Pressed the reset button") } else { (PanelButton::Power, "Pressed the power button") };
    let hold = Duration::from_secs(global.get_power_seconds().clamp(0, 10) as u64);
    let this = app.clone();
    app.run_dialog(async move {
        agent.press(button, hold).await?;
        this.on_ui(move |app, window| app.record(Entry::user(Category::Device, what, window.global::<crate::ui::Session>().get_machine().as_str())));
        Ok::<_, ApiError>(())
    });
}

fn use_sound_card(app: &Arc<App>, window: &AppWindow, choice: usize) {
    let version = view::SOUND_VERSIONS[choice.min(1)];
    work(app, window, "Connected the USB sound card", move |agent| async move {
        let info = agent.device_info().await.map_err(failed)?;
        let with = devices::change(&info, |d| devices::kind(d) == Kind::Sound, Some(devices::sound(version)))?;
        devices::apply(&agent, with).await.map_err(failed)?;
        tokio::time::sleep(SOUND_CARD).await;
        agent.select_audio("uac").await.map_err(failed)
    });
}

/// Another way for a row was picked from its list.
fn choose(app: &Arc<App>, window: &AppWindow, id: &str, index: usize) {
    let (on, facts) = {
        let mut host = lock(&app.host);
        host.modes.insert(id.to_owned(), index);
        (host.shown.iter().flat_map(|s| &s.rows).any(|r| r.id == id && r.on), host.facts.clone())
    };
    match id.split_once(':').unwrap_or((id, "")) {
        ("identity", _) => {
            let (sound, offered) = view::identity_choices(&facts);
            let picked = index.checked_sub(1).and_then(|i| offered.get(i)).map(|i| i.id.clone()).unwrap_or_default();
            let (keyboard, audio) = match (sound, picked.is_empty()) {
                (true, _) => (facts.identity.kbm.clone(), picked),
                (false, true) => Default::default(),
                (false, false) => (picked, facts.identity.audio.clone()),
            };
            work(app, window, "Changed the USB device", move |agent| async move { agent.set_usb_identity(&keyboard, &audio, "").await.map_err(failed) });
        }
        ("edid", _) => {
            if let Some(preset) = facts.edid.presets.get(index).filter(|p| p.id != facts.edid.selected) {
                ask(app, window, Act::Edid(preset.id.clone()));
            }
        }
        ("speed", key) => {
            let Some(step) = facts.power.rows.iter().find(|r| r.key == key).and_then(|r| r.steps.get(index)) else { return };
            let (key, value) = (key.to_owned(), step.value);
            work(app, window, "Changed the KVM's performance", move |agent| async move { agent.set_power_setting(&key, value).await.map_err(failed) });
        }
        // Going back to the full profile needs no further choice.
        ("emulation", _) if index == 0 && facts.profile() != Profile::Full => ask(app, window, Act::Profile(Profile::Full)),
        ("usbaudio", _) if on => use_sound_card(app, window, index),
        ("uplink", _) => {
            uplink::choose_microphone(app, index);
            show_uplinks(app, window);
        }
        ("pad", pad) if on => switch_pad(app, window, pad, index, true),
        ("image", name) if on => switch_image(app, window, name, index, true),
        _ if on => {
            if let Some((kind, start)) = device(id, index) {
                let name = start.server.clone();
                change(app, window, "Changed how a device is connected", move |d| devices::kind(d) == kind && (kind != Kind::Drive || d.name == name), Some(start));
            }
        }
        // Used once it is switched on.
        _ => show(app, window),
    }
}

/// An entry of a row's menu.
fn pick(app: &Arc<App>, window: &AppWindow, id: &str, index: usize) {
    match id.split_once(':').unwrap_or((id, "")) {
        ("monitor", path) => {
            let monitor = lock(&app.host).facts.monitors.iter().find(|m| m.path == path).cloned();
            let Some((monitor, act)) = monitor.and_then(|m| view::monitor_menu(&m).get(index).map(|(act, _)| (m, *act))) else { return };
            match act {
                MonitorAct::Remove => return ask(app, window, Act::RemoveDisplay(monitor.path)),
                MonitorAct::StreamSettings => return super::open_dialog(window, Dialog::VideoSettings),
                _ => {}
            }
            work(app, window, "Changed a screen", move |agent| async move {
                match act {
                    MonitorAct::Enable(on) => agent.set_monitor_enabled(&monitor.monitor_id, on).await,
                    MonitorAct::MakeMain => agent.set_monitor_primary(&monitor.monitor_id).await,
                    MonitorAct::VirtualMain(on) => agent.set_virtual_display_primary(&monitor.path, on).await,
                    MonitorAct::Remove | MonitorAct::StreamSettings => Ok(()),
                }.map_err(failed)
            });
        }
        ("drive", name) => ask(app, window, Act::DeleteImage(name.into())),
        ("image", name) => {
            let Some(agent) = agent(app) else { return };
            if index == 0 { images::copy(app, agent, name) } else { images::forget(app, name) }
            show_images(app, window);
        }
        ("wifi", _) => work(app, window, "Disconnected the KVM from Wi-Fi", move |agent| async move { agent.leave_wifi(index == 1).await.map_err(failed) }),
        _ => {}
    }
}

fn ask(app: &Arc<App>, window: &AppWindow, act: Act) {
    let can_be_main = agent(app).is_some_and(|a| a.can(Capability::DisplayMain));
    let form = {
        let mut host = lock(&app.host);
        let form = Form::of(act, &host.facts, can_be_main);
        host.form = Some(form.clone());
        form
    };
    let global = window.global::<Host>();
    global.set_form_title(form.title.as_str().into());
    global.set_form_note(form.note.as_str().into());
    global.set_form_confirm(form.confirm.into());
    global.set_form_dangerous(form.dangerous);
    global.set_fields(ModelRc::default());
    show_fields(window, &form);
    super::open_dialog(window, Dialog::Host);
}

fn show_fields(window: &AppWindow, form: &Form) {
    let global = window.global::<Host>();
    let fields = form.asked().map(|(index, f)| HostField {
        index: index as i32,
        name: f.name.as_str().into(),
        hint: f.hint.as_str().into(),
        value: f.value.as_str().into(),
        asked: match f.input {
            Input::Text => Asked::Text,
            Input::Choice(_) => Asked::Choice,
            Input::Switch => Asked::Switch,
        },
        options: if let Input::Choice(options) = &f.input { texts(options) } else { ModelRc::default() },
        choice: f.value.parse().unwrap_or(0),
    });
    let fields: Vec<_> = fields.collect();
    let same = global.get_fields().iter().map(|f| f.index).eq(fields.iter().map(|f| f.index));
    // A text box keeps what was typed even when its row is about something else.
    model::update(&if same { global.get_fields() } else { ModelRc::default() }, fields, |m| global.set_fields(m));
}

fn submit(app: &Arc<App>) {
    let (form, facts) = {
        let host = lock(&app.host);
        (host.form.clone(), host.facts.clone())
    };
    let (Some(form), Some(agent)) = (form, agent(app)) else { return };
    let this = app.clone();
    app.run_dialog(async move {
        let title = form.title.clone();
        form.submit(&agent, &facts).await?;
        this.on_ui(move |app, window| {
            app.record(Entry::user(Category::Settings, title.trim_end_matches('?'), window.global::<crate::ui::Session>().get_machine().as_str()));
            {
                let mut host = lock(&app.host);
                host.modes.remove("emulation");
                host.modes.retain(|id, _| !id.starts_with("address:"));
            }
            forget_typing(app, window);
            visit(app, window, window.global::<Host>().get_page());
        });
        Ok::<_, String>(())
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Host, on_open, |app, w, page| {
        super::session::page_opened(app, w, page == HostPage::Control);
        visit(app, w, page);
    });
    on!(app, window, Host, on_activate, |app, w, id| activate(app, w, &id));
    on!(app, window, Host, on_choose, |app, w, id, index| choose(app, w, &id, index.max(0) as usize));
    on!(app, window, Host, on_pick, |app, w, id, index| pick(app, w, &id, index.max(0) as usize));
    on!(app, window, Host, on_edit, |app, w, index, value| {
        let form = {
            let mut host = lock(&app.host);
            let Some(form) = &mut host.form else { return };
            if let Some(field) = form.fields.get_mut(index as usize) {
                field.value = value.into();
            }
            form.clone()
        };
        show_fields(w, &form);
    });
    on!(app, window, Host, on_submit, |app, _w| submit(app));
    on!(app, window, Host, on_type, |app, w, id, text| {
        let mut host = lock(&app.host);
        host.typing.insert(id.into(), text.into());
        // The box has it already: nothing to draw.
        host.shown = view::sections(&host, w.global::<Host>().get_page());
    });
    on!(app, window, Host, on_open_power, |app, w| open_power(app, w));
    on!(app, window, Host, on_press_power, |app, w| press_power(app, w));
    on!(app, window, Host, on_dismiss, |app, w| {
        w.global::<Shell>().set_dialog(Dialog::None);
        lock(&app.host).form = None;
    });
}

#[cfg(test)]
mod tests {
    use i_slint_backend_testing::{AccessibleRole, ElementHandle, mock_elapsed_time};
    use slint::{LogicalSize, platform::{PointerEventButton, WindowEvent}};
    use usbridge_core::{logs::LogBuffer, storage::Storage};

    use super::*;
    use crate::ui::SessionPhase;

    #[test]
    fn a_drive_can_be_connected_in_another_way() {
        i_slint_backend_testing::init_no_event_loop();
        usbridge_core::init_tls();
        let data = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let window = AppWindow::new().unwrap();
        window.window().set_size(LogicalSize::new(1280.0, 800.0));
        let app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
        window.global::<crate::ui::Session>().set_phase(SessionPhase::Live);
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
