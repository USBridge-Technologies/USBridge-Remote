//! Gives devices to a host over a connection.

use std::{collections::HashMap, io, net::SocketAddr, sync::{Arc, Mutex}, time::Duration};

use tokio::{io::{AsyncRead, AsyncWrite, AsyncWriteExt, split}, net::TcpListener, sync::{mpsc, oneshot, watch}, task::{AbortHandle, JoinSet}, time::{sleep, timeout}};

use crate::{Backend, Reply, descriptors::Descriptors, lock, tunnel::{self, Keys}, wire::{self, Asked, Card, Command, Question}};

/// To say what is wanted.
const PATIENCE: Duration = Duration::from_secs(120);
/// For the host before to let go of a device.
const HANDOVER: Duration = Duration::from_secs(3);

/// A device to be given to a host, one at a time.
pub struct Device {
    card: Card,
    pub(crate) known: Descriptors,
    backend: Box<dyn Backend>,
    /// Dropped, it ends the session of now.
    session: Mutex<Option<oneshot::Sender<()>>>,
    busy: tokio::sync::Mutex<()>,
    taken: watch::Sender<bool>,
}

/// As long as a host has the device.
struct Taken<'a>(&'a watch::Sender<bool>);

impl Drop for Taken<'_> {
    fn drop(&mut self) {
        self.0.send_replace(false);
    }
}

impl Device {
    /// `id` is how hosts ask for it. The speeds are numbered as in Linux.
    pub fn new(id: &str, speed: u32, known: &Descriptors, backend: Box<dyn Backend>) -> Self {
        let byte = |at: usize| known.device.get(at).copied().unwrap_or_default();
        let word = |at| u16::from_le_bytes([byte(at), byte(at + 1)]);
        let card = Card {
            id: id.into(),
            speed,
            vendor: word(8),
            product: word(10),
            release: word(12),
            class: [byte(4), byte(5), byte(6)],
            configuration: known.configuration.get(5).copied().unwrap_or(1),
            configurations: byte(17),
            interfaces: known.interfaces(),
            hid_usage: [0; 2],
        };
        Self { card, known: known.clone(), backend, session: Mutex::default(), busy: tokio::sync::Mutex::default(), taken: watch::Sender::new(false) }
    }

    /// What it is for, by its report descriptor: usage page and usage.
    pub fn used_for(mut self, usage: [u16; 2]) -> Self {
        self.card.hid_usage = usage;
        self
    }

    pub fn id(&self) -> &str {
        &self.card.id
    }

    /// Whether a host has it.
    pub fn taken(&self) -> watch::Receiver<bool> {
        self.taken.subscribe()
    }

    /// There is one device: who comes later has it, or the host would show
    /// it twice. That also clears a session whose host vanished.
    async fn session(&self, from: impl AsyncRead + Unpin, mut to: impl AsyncWrite + Unpin) -> io::Result<()> {
        let (own, taken) = oneshot::channel();
        *lock(&self.session) = Some(own);
        let _busy = timeout(HANDOVER, self.busy.lock()).await;
        to.write_all(&wire::import(Some(&self.card))).await?;
        self.taken.send_replace(true);
        let _taken = Taken(&self.taken);
        let (answers, mut answered) = mpsc::unbounded_channel::<Vec<u8>>();
        let write = async {
            while let Some(answer) = answered.recv().await {
                to.write_all(&answer).await?;
            }
            Ok(())
        };
        tokio::select! {
            done = self.take(from, &answers) => done,
            done = write => done,
            _ = taken => {
                tracing::info!(target: "usbip", device = self.card.id, "another host took it");
                Ok(())
            }
        }
    }

    /// Hosts send the next request before the last is answered, and take
    /// back those they no longer want.
    async fn take(&self, mut from: impl AsyncRead + Unpin, answers: &mpsc::UnboundedSender<Vec<u8>>) -> io::Result<()> {
        let pending: Arc<Mutex<HashMap<u32, AbortHandle>>> = Arc::default();
        // Ends them all when it is dropped.
        let mut running = JoinSet::new();
        while let Some(command) = wire::command(&mut from).await? {
            while running.try_join_next().is_some() {}
            match command {
                Command::Submit(urb) => {
                    let asked = Asked::from(&urb);
                    let packets = urb.packets.clone();
                    // Not in the task: that keeps the order.
                    let reply = self.backend.submit(urb);
                    let (waiting, answers) = (pending.clone(), answers.clone());
                    let mut now = lock(&pending);
                    let task = running.spawn(async move {
                        let mut reply: Reply = reply.await;
                        if reply.packets.len() != packets.len() {
                            reply.packets = wire::none_moved(packets);
                        }
                        // An answer after "taken back" would confuse the host.
                        let mut waiting = lock(&waiting);
                        if waiting.remove(&asked.seq).is_some() {
                            let _ = answers.send(wire::submitted(asked, &reply));
                        }
                    });
                    now.insert(asked.seq, task);
                }
                Command::Unlink { seq, of } => {
                    let mut now = lock(&pending);
                    if let Some(task) = now.remove(&of) {
                        task.abort();
                    }
                    let _ = answers.send(wire::unlinked(seq));
                }
            }
        }
        Ok(())
    }
}

/// Speaks with one host until it leaves. `asked` is told if it only wants to
/// know what there is.
pub async fn serve(stream: impl AsyncRead + AsyncWrite, devices: &[Device], asked: impl FnOnce()) -> io::Result<()> {
    let (mut from, mut to) = split(stream);
    let (mut from, mut to) = (std::pin::pin!(&mut from), std::pin::pin!(&mut to));
    match timeout(PATIENCE, wire::question(&mut from)).await?? {
        Question::List => {
            asked();
            to.write_all(&wire::list(devices.iter().map(|d| &d.card))).await?;
            to.shutdown().await
        }
        Question::Import(id) => match devices.iter().find(|d| d.card.id == id) {
            Some(device) => device.session(from, to).await,
            None => to.write_all(&wire::import(None)).await,
        },
    }
}

/// Devices that can be fetched at an address, until this is dropped.
pub struct Export {
    address: SocketAddr,
    task: AbortHandle,
}

impl Export {
    /// Only for those who have a key.
    pub async fn open(address: SocketAddr, devices: impl Into<Arc<[Device]>>, keys: Arc<Keys>) -> io::Result<Self> {
        let listener = TcpListener::bind(address).await?;
        let address = listener.local_addr()?;
        let task = tokio::spawn(accept(listener, devices.into(), keys)).abort_handle();
        Ok(Self { address, task })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn accept(listener: TcpListener, devices: Arc<[Device]>, keys: Arc<Keys>) {
    // Ends with this task.
    let mut hosts = JoinSet::new();
    loop {
        let Ok((stream, who)) = listener.accept().await else {
            sleep(Duration::from_millis(200)).await;
            continue;
        };
        while hosts.try_join_next().is_some() {}
        let (devices, keys) = (devices.clone(), keys.clone());
        let _ = stream.set_nodelay(true);
        hosts.spawn(async move {
            if let Err(error) = welcome(stream, &devices, &keys).await {
                tracing::warn!(target: "usbip", %who, %error, "a host left");
            }
        });
    }
}

/// Serves one host that has a key, whichever way it came.
pub async fn welcome(stream: impl AsyncRead + AsyncWrite + Unpin, devices: &[Device], keys: &Keys) -> io::Result<()> {
    let (tunnel, plain, with) = tunnel::accept(stream, keys).await?;
    let (sealed, served) = tokio::join!(tunnel, serve(plain, devices, || keys.renew(with)));
    sealed.and(served)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, duplex};

    use super::*;
    use crate::{gamepad::{Gamepad, State}, wire::host::Host};

    const SETUP: [u8; 8] = [0x80, 6, 0, 1, 0, 0, 18, 0];

    fn connect(devices: &Arc<[Device]>) -> Host {
        let (near, far) = duplex(4096);
        let devices = devices.clone();
        tokio::spawn(async move { serve(far, &devices, || ()).await });
        Host(near)
    }

    fn pads() -> (Gamepad, Arc<[Device]>) {
        let pad = Gamepad::new("1");
        let devices = [pad.device("pad-1")].into();
        (pad, devices)
    }

    #[tokio::test]
    async fn lists_its_devices() {
        let (_, devices) = pads();
        let list = connect(&devices).list().await;
        assert_eq!(list[..12], [1, 0x11, 0, 5, 0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(list.len(), 12 + 312 + 4 * 4 + 4);
        assert_eq!(list[12 + 312..][..4], [0xff, 0x5d, 1, 0]);
    }

    #[tokio::test]
    async fn a_host_uses_a_device() {
        let (pad, devices) = pads();
        assert!(connect(&devices).import("other").await.is_none());
        let mut host = connect(&devices);
        let card = host.import("pad-1").await.unwrap();
        assert_eq!(card[256 + 32 + 12..][..6], [0x04, 0x5e, 0x02, 0x8e, 0x01, 0x14]);
        let mut taken = devices[0].taken();
        assert!(*taken.borrow_and_update());
        host.submit(1, 0, true, 18, SETUP, &[]).await;
        let (kind, seq, status, data) = host.answer().await;
        assert_eq!((kind, seq, status, data.len()), (3, 1, 0, 18));
        // The first tells how it is now, the next waits, which stops nobody.
        host.submit(2, 1, true, 32, [0; 8], &[]).await;
        assert_eq!(host.answer().await.3.len(), 20);
        host.submit(3, 1, true, 32, [0; 8], &[]).await;
        host.submit(4, 1, false, 3, [0; 8], &[1, 3, 6]).await;
        assert_eq!(host.answer_out().await, (3, 4, 0, 3));
        host.submit(5, 1, true, 32, [0; 8], &[]).await;
        // Taken back, it gets no answer and no report.
        host.unlink(6, 3).await;
        assert_eq!(host.answer().await.0, 4);
        pad.set(State { buttons: 1, ..State::default() });
        let (_, seq, _, data) = host.answer().await;
        assert_eq!((seq, data[2]), (5, 1));
        drop(host);
        taken.changed().await.unwrap();
        assert!(!*taken.borrow());
    }

    #[tokio::test]
    async fn the_later_host_has_it() {
        let (_, devices) = pads();
        let mut first = connect(&devices);
        first.import("pad-1").await.unwrap();
        first.submit(1, 2, true, 32, [0; 8], &[]).await;
        let mut second = connect(&devices);
        second.import("pad-1").await.unwrap();
        assert_eq!(first.0.read(&mut [0; 1]).await.unwrap(), 0);
        second.submit(1, 0, true, 18, SETUP, &[]).await;
        assert_eq!(second.answer().await.2, 0);
    }
}
