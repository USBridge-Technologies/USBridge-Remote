//! USB devices of this computer for the machine. The machine's USB broker is
//! told of one, comes back for it, and there it is as if plugged in.
//!
//! A tablet goes with the stream instead when there is one, which is faster.

use std::{collections::HashMap, io, net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr}, path::PathBuf, sync::{Arc, Mutex, Weak, atomic::{AtomicU8, Ordering}}, time::Duration};

use tokio::{sync::{oneshot, watch}, task::{JoinHandle, spawn_blocking}, time::timeout};
use usbridge_core::api::{AgentClient, ApiError, Capability, types::PassthroughStatus};
use usbridge_stream::{RawHid, pads::Capture};
use usbridge_tailnet::{Inbound, Node};
use usbridge_usb::{Found, Kind, Problem, Reader};
use usbridge_usbip::{Device, Export, attach::{AttachError, Link, Offer}, gamepad::{self, Gamepad}, tunnel::{Keys, new_key}, wacom::Tablet, welcome};

use super::{media::Media, pads};
use crate::{app::{App, lock}, tailnet::{Line, Side}};

pub use usbridge_usb::SUPPORTED;

/// The port that USB over a network usually has. Firewalls may know it.
const PORT: u16 = 3240;
const SPARE_PORTS: u16 = 8;
/// The machine's driver has the device by then.
const TAKING: Duration = Duration::from_secs(30);
const FAREWELL: Duration = Duration::from_secs(5);
/// A pen that rests says so once more, in case that was lost.
const REST: Duration = Duration::from_millis(20);
/// As many tablets as go with a stream.
const SLOTS: u8 = 4;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Off,
    /// On its way there or back.
    Busy(bool),
    On,
    Failed(String),
}

struct Going {
    stage: Stage,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

#[derive(Default)]
pub struct Usb {
    found: Mutex<Vec<Found>>,
    going: Mutex<HashMap<String, Going>>,
    /// A bit for each that is in use.
    slots: Arc<AtomicU8>,
}

pub fn here(app: &App) -> Vec<(Found, Stage)> {
    let going = lock(&app.usb.going);
    lock(&app.usb.found).iter().map(|f| (f.clone(), going.get(&f.id).map(|g| g.stage.clone()).unwrap_or_default())).collect()
}

/// Asks the system anew what is plugged in.
pub async fn look(app: &Arc<App>) {
    if SUPPORTED && let Ok(found) = spawn_blocking(usbridge_usb::list).await {
        *lock(&app.usb.found) = found;
    }
}

/// Where it is noted what this app switched off here for a tablet.
fn note(app: &App) -> PathBuf {
    app.storage.path("tablet-off.txt")
}

/// Puts right what a run that ended badly left.
pub fn repair(app: &App) {
    let note = note(app);
    if note.exists() {
        app.runtime.spawn_blocking(move || usbridge_usb::restore(&note));
    }
}

/// Gives the machine a device, or takes it back.
pub fn toggle(app: &Arc<App>, id: &str) {
    let mut going = lock(&app.usb.going);
    if let Some(now) = going.get_mut(id).filter(|g| g.task.as_ref().is_some_and(|t| !t.is_finished())) {
        if let Some(stop) = now.stop.take() {
            now.stage = Stage::Busy(false);
            let _ = stop.send(());
        }
        return;
    }
    let Some(device) = lock(&app.usb.found).iter().find(|f| f.id == id).cloned() else { return };
    let (stop, stopped) = oneshot::channel();
    let task = app.runtime.spawn(run(app.clone(), device, stopped));
    going.insert(id.to_owned(), Going { stage: Stage::Busy(true), stop: Some(stop), task: Some(task) });
}

fn set(app: &Arc<App>, id: &str, stage: Stage) {
    if let Some(now) = lock(&app.usb.going).get_mut(id) {
        // Not after the user has changed their mind.
        if stage != Stage::On || now.stop.is_some() {
            now.stage = stage;
        }
    }
    app.on_ui(crate::pages::host::show_usb);
}

async fn run(app: Arc<App>, device: Found, mut stop: oneshot::Receiver<()>) {
    tracing::info!(target: "usb", device = device.name, kind = ?device.kind, "on its way to the machine");
    let given = tokio::select! {
        biased;
        _ = &mut stop => None,
        given = give(&app, &device) => Some(given),
    };
    let result = match given {
        None => Ok(()),
        Some(Err(why)) => Err(why),
        Some(Ok(mut given)) => {
            set(&app, &device.id, Stage::On);
            tokio::select! {
                _ = &mut stop => {
                    given.leave().await;
                    Ok(())
                }
                () = given.ended() => Err("The machine let go of the device.".to_owned()),
            }
        }
    };
    if let Err(error) = &result {
        tracing::warn!(target: "usb", device = device.name, %error, "not with the machine");
    }
    set(&app, &device.id, result.map_or_else(Stage::Failed, |()| Stage::Off));
}

/// The session is over. The tasks are for who wants to wait.
pub fn stop(app: &App) -> Vec<JoinHandle<()>> {
    let all: Vec<_> = lock(&app.usb.going).drain().collect();
    // Dropped, `stop` ends the task as well.
    all.into_iter().filter_map(|(_, going)| going.task).collect()
}

/// The app is closing: the devices work here again.
pub fn finish(app: &App) {
    let tasks = stop(app);
    app.runtime.block_on(async {
        for task in tasks {
            let _ = timeout(FAREWELL, task).await;
        }
        let _ = spawn_blocking(usbridge_usb::settle).await;
    });
}

/// What feeds a device that is made anew there.
enum Source {
    Tablet(#[allow(dead_code, reason = "reads until it is dropped")] Reader),
    Gamepad(#[allow(dead_code, reason = "as above")] Capture),
}

/// Through which the machine comes for a device.
enum Door {
    Here(#[allow(dead_code, reason = "open until it is dropped")] Export),
    Tailnet(#[allow(dead_code, reason = "as above")] Inbound<Node>),
}

enum Given {
    /// By the machine's broker.
    Usb { link: Option<Link<Line>>, _door: Door, _source: Option<Source> },
    /// With the stream.
    Stream { _reader: Reader, tablet: Arc<Streamed> },
}

impl Given {
    async fn ended(&mut self) {
        match self {
            Self::Usb { link: Some(link), .. } => link.ended().await,
            Self::Usb { .. } => {}
            Self::Stream { tablet, .. } => tablet.rest().await,
        }
    }

    async fn leave(&mut self) {
        if let Self::Usb { link, .. } = self && let Some(link) = link.take() {
            link.leave().await;
        }
    }
}

fn plain(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// What the machine itself says is wrong, or else what went wrong here.
fn reason(status: &PassthroughStatus, error: String) -> String {
    let ready = status.available && status.broker_alive;
    let said = [&status.broker_error, &status.driver_hint].into_iter().find(|t| !t.is_empty());
    said.filter(|_| !ready).map_or(error, |said| format!("The machine is not ready for USB devices: {said}"))
}

async fn give(app: &Arc<App>, found: &Found) -> Result<Given, String> {
    match found.kind {
        Kind::Protected => return Err("This computer is used with this device.".into()),
        Kind::Paced => return Err(Problem::Paced.to_string()),
        _ => {}
    }
    let target = app.remote.target().ok_or("There is no session.")?;
    let agent = target.agent.as_ref().ok_or("This machine has no USBridge agent.")?;
    let status = agent.open_passthrough().await.map_err(|error| match error {
        ApiError::Unsupported => "This machine does not take USB devices.".into(),
        error => plain(error),
    })?;
    if found.kind == Kind::Tablet && agent.can(Capability::Pen) && app.remote.media().is_some_and(|m| m.takes_tablets()) {
        return stream(app, found).await;
    }
    attach(app, found, agent, &target.host, &status).await.map_err(|error| reason(&status, error))
}

async fn attach(app: &Arc<App>, found: &Found, agent: &AgentClient, host: &str, status: &PassthroughStatus) -> Result<Given, String> {
    let (line, side) = app.tailnet.dial(host, &ports(status, usbridge_core::connection::is_tailnet_host(host))).await.map_err(|e| AttachError::Io(e).to_string())?;
    let mut link = Link::open(line, agent.secret()).await.map_err(plain)?;
    // Only now: the machine is there, and this takes it from this computer.
    let (device, source) = open(app, found).await?;
    let taken = device.taken();
    let (key, number) = new_key(agent.secret(), device.id());
    let keys = Arc::new(Keys::default());
    keys.add(key);
    let devices: Arc<[Device]> = vec![device].into();
    let (door, port) = door(side, devices.clone(), keys).await.map_err(|e| format!("No port could be opened for the device: {e}."))?;
    link.attach(&Offer::of(&devices[0], port, number)).await.map_err(plain)?;
    let refused = match found.kind {
        Kind::Tablet => "The machine did not take the tablet. Tablets need the Pro plan there.",
        _ => "The machine did not take the device. It may not be allowed there.",
    };
    match timeout(TAKING, async {
        tokio::select! {
            there = has(taken) => there,
            () = link.ended() => false,
        }
    })
    .await
    {
        Ok(true) => Ok(Given::Usb { link: Some(link), _door: door, _source: source }),
        Ok(false) => Err(refused.into()),
        Err(_) => Err("The machine did not come for the device. A firewall on this computer may keep it out.".into()),
    }
}

async fn has(mut taken: watch::Receiver<bool>) -> bool {
    taken.wait_for(|t| *t).await.is_ok()
}

/// Where the broker may listen, the likely one first. In a tailnet the agent
/// answers for it at the port it is set to, whichever it really has.
fn ports(status: &PassthroughStatus, tailnet: bool) -> Vec<u16> {
    let mut all = [status.listen_port, status.configured_port];
    if tailnet {
        all.reverse();
    }
    let mut all: Vec<_> = all.into_iter().filter(|p| *p != 0).collect();
    all.dedup();
    all
}

async fn door(side: Side, devices: Arc<[Device]>, keys: Arc<Keys>) -> io::Result<(Door, u16)> {
    match side {
        Side::Here(address) => {
            let any = match address {
                address if address.is_loopback() => address,
                IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
                IpAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
            };
            let open = |port| Export::open(SocketAddr::new(any, port), devices.clone(), keys.clone());
            let export = match open(PORT).await {
                Ok(export) => export,
                // Another program shares devices, or this one another.
                Err(_) => open(0).await?,
            };
            let port = export.address().port();
            Ok((Door::Here(export), port))
        }
        Side::Tailnet(node) => {
            let inbound = Inbound::new(node);
            let mut last = io::ErrorKind::AddrInUse.into();
            for port in PORT..PORT + SPARE_PORTS {
                let (devices, keys) = (devices.clone(), keys.clone());
                let serve = move |stream| {
                    let (devices, keys) = (devices.clone(), keys.clone());
                    async move { welcome(stream, &devices, &keys).await }
                };
                match inbound.serve(port, serve).await {
                    Ok(()) => return Ok((Door::Tailnet(inbound), port)),
                    Err(error) => last = error,
                }
            }
            Err(last)
        }
    }
}

async fn open(app: &Arc<App>, found: &Found) -> Result<(Device, Option<Source>), String> {
    let id = usbridge_usb::bus_id(&found.id);
    match found.kind {
        Kind::Tablet => {
            let tablet = Tablet::new(found.vendor, found.product, &found.name).ok_or("This tablet is not known.")?;
            let device = tablet.device(&id);
            let reader = read(app, found, move |report| {
                tablet.tell(report);
            })
            .await?;
            Ok((device, Some(Source::Tablet(reader))))
        }
        Kind::Gamepad => {
            pads::look(app).await;
            let all = lock(&app.usb.found).clone();
            let read = pads::found(app);
            let place = pads::together(&read, &all).into_iter().position(|i| i.is_some_and(|i| all[i].id == found.id));
            let pad = &read[place.ok_or("Windows does not say which gamepad this is.")?];
            let made = Gamepad::new(&id);
            let device = made.device(&id);
            let sink = move |state: Option<usbridge_stream::pads::State>| {
                let state = state.unwrap_or_default();
                // The same bits as in XInput; the rest it does not have.
                made.set(gamepad::State { buttons: state.buttons as u16, triggers: state.triggers, sticks: [state.left[0], state.left[1], state.right[0], state.right[1]] });
            };
            let capture = Capture::start(&pad.id, sink).ok_or("The gamepad could not be read.")?;
            Ok((device, Some(Source::Gamepad(capture))))
        }
        _ => usbridge_usb::claim(&found.id).await.map(|device| (device, None)).map_err(plain),
    }
}

async fn read(app: &Arc<App>, found: &Found, sink: impl Fn(&[u8]) + Send + Sync + 'static) -> Result<Reader, String> {
    let (id, note) = (found.id.clone(), note(app));
    let started = spawn_blocking(move || Reader::start(&id, &note, sink)).await.map_err(plain)?;
    started.map_err(|error| format!("The tablet cannot be read: {error}."))
}

/// A tablet that the streamer makes anew.
struct Streamed {
    app: Weak<App>,
    tablet: Tablet,
    slots: Arc<AtomicU8>,
    slot: u8,
    /// The stream that has the model; a new one knows nothing.
    told: Mutex<Weak<Media>>,
    last: watch::Sender<Option<(u8, Vec<u8>)>>,
}

fn take_slot(slots: &AtomicU8) -> Option<u8> {
    let free = |used: u8| (0..SLOTS).find(|n| used & 1 << n == 0);
    slots.fetch_update(Ordering::AcqRel, Ordering::Acquire, |used| free(used).map(|n| used | 1 << n)).ok().and_then(free)
}

impl Streamed {
    fn media(&self) -> Option<Arc<Media>> {
        self.app.upgrade()?.remote.media().filter(|m| m.takes_tablets())
    }

    fn greet(&self, media: &Arc<Media>) {
        let mut told = lock(&self.told);
        if !told.ptr_eq(&Arc::downgrade(media)) && media.tablet(RawHid::Model, self.slot, &self.tablet.model(), true) {
            *told = Arc::downgrade(media);
        }
    }

    fn tell(&self, report: &[u8]) {
        let (Some(media), Some((endpoint, report))) = (self.media(), self.tablet.unwrap(report)) else { return };
        self.greet(&media);
        media.tablet(RawHid::Report(endpoint), self.slot, report, false);
        self.last.send_replace(Some((endpoint, report.to_vec())));
    }

    /// Says the last report again whenever the pen rests. Ends never.
    async fn rest(&self) {
        let mut last = self.last.subscribe();
        while last.changed().await.is_ok() {
            while timeout(REST, last.changed()).await.is_ok() {}
            let report = last.borrow_and_update().clone();
            if let (Some((endpoint, report)), Some(media)) = (report, self.media()) {
                media.tablet(RawHid::Report(endpoint), self.slot, &report, true);
            }
        }
    }
}

impl Drop for Streamed {
    fn drop(&mut self) {
        if let Some(media) = self.media() {
            media.tablet(RawHid::Unplug, self.slot, &[], true);
        }
        self.slots.fetch_and(!(1 << self.slot), Ordering::AcqRel);
    }
}

async fn stream(app: &Arc<App>, found: &Found) -> Result<Given, String> {
    let tablet = Tablet::new(found.vendor, found.product, &found.name).ok_or("This tablet is not known.")?;
    let slots = app.usb.slots.clone();
    let slot = take_slot(&slots).ok_or("The stream has no room for another tablet.")?;
    let tablet = Arc::new(Streamed { app: app.me(), tablet, slots, slot, told: Mutex::default(), last: watch::Sender::new(None) });
    let to = tablet.clone();
    let reader = read(app, found, move |report| to.tell(report)).await?;
    if let Some(media) = tablet.media() {
        tablet.greet(&media);
    }
    Ok(Given::Stream { _reader: reader, tablet })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_likely_port_is_first() {
        let status = |listen_port, configured_port| PassthroughStatus { listen_port, configured_port, ..Default::default() };
        assert_eq!(ports(&status(8091, 8090), false), [8091, 8090]);
        assert_eq!(ports(&status(8091, 8090), true), [8090, 8091]);
        assert_eq!((ports(&status(8090, 8090), true), ports(&status(8090, 0), true)), (vec![8090], vec![8090]));
    }

    #[test]
    fn what_the_machine_says_goes_first() {
        let mut status = PassthroughStatus { driver_hint: "usbip-win2 is not installed.".into(), ..Default::default() };
        assert!(reason(&status, "refused".into()).contains("usbip-win2"));
        (status.available, status.broker_alive) = (true, true);
        assert_eq!(reason(&status, "refused".into()), "refused");
    }

    #[test]
    fn a_stream_has_room_for_four() {
        let slots = AtomicU8::new(0b10);
        assert_eq!([0; 4].map(|_| take_slot(&slots)), [Some(0), Some(2), Some(3), None]);
    }
}
