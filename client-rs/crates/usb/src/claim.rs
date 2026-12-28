//! Takes a device from the system and answers for it what another computer
//! asks.

use std::{collections::HashMap, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::Duration};

use nusb::{ErrorKind, Interface, MaybeFuture, Speed, descriptors::TransferType, transfer::{Bulk, ControlIn, ControlOut, ControlType, Interrupt, Recipient}};
use tokio::sync::{mpsc, oneshot};
use usbridge_usbip::{Answer, Backend, Device, Reply, Urb, descriptors::{Descriptors, Setup}};

use crate::{Problem, list::id, pipe::{self, Incoming, Job, Outgoing, failure}};

const CONTROL: Duration = Duration::from_secs(5);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn problem(error: &nusb::Error) -> Problem {
    match error.kind() {
        ErrorKind::Disconnected | ErrorKind::NotFound => Problem::Gone,
        ErrorKind::Busy => Problem::InUse,
        ErrorKind::PermissionDenied => Problem::NotAllowed,
        ErrorKind::Unsupported if cfg!(windows) => Problem::NeedsDriver,
        _ => Problem::Other(error.to_string()),
    }
}

/// As Linux numbers them.
fn speed(speed: Option<Speed>) -> u32 {
    match speed {
        Some(Speed::Low) => 1,
        Some(Speed::High) => 3,
        Some(Speed::Super) => 5,
        Some(Speed::SuperPlus) => 6,
        _ => 2,
    }
}

struct Shared {
    known: Descriptors,
    interfaces: Vec<Interface>,
    pipes: Mutex<HashMap<u8, mpsc::UnboundedSender<Job>>>,
    /// Interfaces are switched over one after the other.
    switching: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
struct Claimed(Arc<Shared>);

/// Takes the device with this id. It is given back when the result is dropped.
pub async fn claim(wanted: &str) -> Result<Device, Problem> {
    let all = tokio::task::spawn_blocking(|| nusb::list_devices().wait().map(Iterator::collect::<Vec<_>>)).await.map_err(|e| Problem::Other(e.to_string()))?;
    let info = all.map_err(|e| problem(&e))?.into_iter().find(|d| id(d) == wanted).ok_or(Problem::Gone)?;
    let device = info.open().await.map_err(|e| problem(&e))?;
    let (configuration, numbers) = {
        let configuration = device.active_configuration().map_err(|_| Problem::Other("it is not configured".into()))?;
        // Whatever setting it is in.
        let paced = |number| configuration.interface_alt_settings().filter(|i| i.interface_number() == number).any(|i| i.endpoints().any(|e| e.transfer_type() == TransferType::Isochronous));
        let numbers: Vec<_> = configuration.interfaces().map(|i| i.interface_number()).filter(|n| !paced(*n)).collect();
        (configuration.as_bytes().to_vec(), numbers)
    };
    if numbers.is_empty() {
        return Err(Problem::Paced);
    }
    let (mut interfaces, mut refusal) = (Vec::new(), Problem::Gone);
    for number in numbers {
        match device.detach_and_claim_interface(number).await {
            Ok(interface) => interfaces.push(interface),
            Err(error) => {
                tracing::info!(target: "usb", number, %error, "an interface stays with the system");
                refusal = problem(&error);
            }
        }
    }
    if interfaces.is_empty() {
        return Err(refusal);
    }
    let mut known = Descriptors { device: device.device_descriptor().as_bytes().to_vec(), configuration, strings: Vec::new() };
    known.keep(&interfaces.iter().map(Interface::interface_number).collect::<Vec<_>>());
    let speed = speed(device.speed());
    let claimed = Claimed(Arc::new(Shared { known, interfaces, pipes: Mutex::default(), switching: tokio::sync::Mutex::default() }));
    let usage = claimed.0.usage().await;
    tracing::info!(target: "usb", device = wanted, interfaces = claimed.0.interfaces.len(), ?usage, "taken from the system");
    Ok(Device::new(&crate::bus_id(wanted), speed, &claimed.0.known, Box::new(claimed.clone())).used_for(usage))
}

impl Shared {
    fn interface(&self, number: u8) -> Option<&Interface> {
        self.interfaces.iter().find(|i| i.interface_number() == number)
    }

    /// The one that has the endpoint now.
    fn with_endpoint(&self, address: u8) -> Option<(&Interface, TransferType)> {
        self.interfaces.iter().find_map(|interface| {
            let settings = interface.descriptor()?;
            let endpoint = settings.endpoints().find(|e| e.address() == address)?;
            Some((interface, endpoint.transfer_type()))
        })
    }

    fn pipe(&self, address: u8) -> Option<mpsc::UnboundedSender<Job>> {
        let mut pipes = lock(&self.pipes);
        if let Some(pipe) = pipes.get(&address).filter(|p| !p.is_closed()) {
            return Some(pipe.clone());
        }
        let (interface, kind) = self.with_endpoint(address)?;
        let (to, jobs) = mpsc::unbounded_channel();
        let started = match (kind, address & 0x80 != 0) {
            (TransferType::Bulk, true) => interface.endpoint::<Bulk, _>(address).map(|e| tokio::spawn(pipe::run(Incoming(e), jobs))),
            (TransferType::Bulk, false) => interface.endpoint::<Bulk, _>(address).map(|e| tokio::spawn(pipe::run(Outgoing(e), jobs))),
            (TransferType::Interrupt, true) => interface.endpoint::<Interrupt, _>(address).map(|e| tokio::spawn(pipe::run(Incoming(e), jobs))),
            (TransferType::Interrupt, false) => interface.endpoint::<Interrupt, _>(address).map(|e| tokio::spawn(pipe::run(Outgoing(e), jobs))),
            _ => return None,
        };
        if let Err(error) = started {
            tracing::warn!(target: "usb", address, %error, "an endpoint cannot be used");
            return None;
        }
        pipes.insert(address, to.clone());
        Some(to)
    }

    /// Another setting of an interface has other endpoints.
    async fn switch(&self, number: u8, setting: u8) -> Reply {
        let _one = self.switching.lock().await;
        let Some(interface) = self.interface(number) else { return Reply::stall() };
        let addresses: Vec<_> = interface.descriptor().into_iter().flat_map(|d| d.endpoints().map(|e| e.address()).collect::<Vec<_>>()).collect();
        for address in addresses {
            let pipe = lock(&self.pipes).remove(&address);
            let (done, ended) = oneshot::channel();
            if pipe.is_some_and(|p| p.send(Job::End(done)).is_ok()) {
                let _ = ended.await;
            }
        }
        if interface.set_alt_setting(setting).await.is_ok() { Reply::default() } else { Reply::stall() }
    }

    async fn clear(&self, address: u8) -> Reply {
        let (done, cleared) = oneshot::channel();
        let asked = self.pipe(address).is_some_and(|p| p.send(Job::Clear(done)).is_ok());
        if asked && cleared.await.unwrap_or(false) { Reply::default() } else { Reply::stall() }
    }

    async fn control(&self, urb: Urb) -> Reply {
        const DEVICE: u8 = 1;
        const CONFIGURATION: u8 = 2;
        let setup = Setup::from(&urb);
        let [index, _] = setup.index.to_le_bytes();
        match (setup.kind, setup.request, setup.descriptor()) {
            // As it is given away: perhaps not whole.
            (0x80, _, Some((DEVICE | CONFIGURATION, _))) => {
                return self.known.answer(setup).map_or_else(Reply::stall, |data| Reply::data(data, urb.length));
            }
            // Address and configuration: this computer has done that.
            (0, 5 | 9, _) => return Reply::default(),
            (1, 11, _) => return self.switch(index, setup.value as u8).await,
            (2, 1, _) if setup.value == 0 => return self.clear(index).await,
            _ => {}
        }
        let recipient = match setup.kind & 0x1f {
            0 => Recipient::Device,
            1 => Recipient::Interface,
            2 => Recipient::Endpoint,
            _ => Recipient::Other,
        };
        let through = match recipient {
            Recipient::Interface => self.interface(index),
            Recipient::Endpoint => self.with_endpoint(index).map(|(interface, _)| interface),
            _ => self.interfaces.first(),
        };
        let Some(through) = through else { return Reply::stall() };
        let control_type = match setup.kind >> 5 & 3 {
            0 => ControlType::Standard,
            1 => ControlType::Class,
            _ => ControlType::Vendor,
        };
        let Setup { request, value, index, .. } = setup;
        let done = if urb.to_host {
            through.control_in(ControlIn { control_type, recipient, request, value, index, length: urb.length as u16 }, CONTROL).await
        } else {
            through.control_out(ControlOut { control_type, recipient, request, value, index, data: &urb.data }, CONTROL).await.map(|()| Vec::new())
        };
        done.map_or_else(|error| Reply { status: failure(error), ..Reply::default() }, |data| Reply::data(data, urb.length))
    }

    /// The machine asks it to tell what needs a license there.
    async fn usage(&self) -> [u16; 2] {
        for interface in &self.interfaces {
            let Some(settings) = interface.descriptor().filter(|d| d.class() == 3) else { continue };
            let length = settings.descriptors().find(|d| d.descriptor_type() == 0x21 && d.len() >= 9).map_or(0, |d| u16::from_le_bytes([d[7], d[8]]));
            let ask = ControlIn { control_type: ControlType::Standard, recipient: Recipient::Interface, request: 6, value: 0x2200, index: interface.interface_number().into(), length };
            if let Ok(report) = interface.control_in(ask, CONTROL).await
                && let Some(usage) = usbridge_usbip::usage(&report)
            {
                return usage;
            }
        }
        [0; 2]
    }
}

impl Backend for Claimed {
    fn submit(&self, urb: Urb) -> Answer {
        let shared = self.0.clone();
        if urb.endpoint == 0 {
            return Box::pin(async move { shared.control(urb).await });
        }
        let (to, answer) = oneshot::channel();
        let job = Job::Move { data: urb.data, length: urb.length, to };
        // Now, so the order stays.
        let asked = urb.packets.is_empty() && shared.pipe(urb.endpoint | if urb.to_host { 0x80 } else { 0 }).is_some_and(|p| p.send(job).is_ok());
        Box::pin(async move {
            if !asked {
                return Reply::stall();
            }
            answer.await.unwrap_or_else(|_| Reply::stall())
        })
    }
}
