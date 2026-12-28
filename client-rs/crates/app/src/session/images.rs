//! Disk images of this computer for a KVM, which makes a USB stick or a
//! CD-ROM of them. It reads one over the network while the machine uses it, or
//! gets a copy to keep.

use std::{collections::HashMap, fs, io, net::{IpAddr, SocketAddr}, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::{Duration, Instant}};

use tokio::{net::TcpListener, task::{AbortHandle, JoinSet, spawn_blocking}, time::{sleep, timeout}};
use usbridge_core::api::{AgentClient, types::{Device, DeviceStart}};
use usbridge_nbd::Image;
use usbridge_tailnet::{Inbound, Node};

use crate::{app::{App, lock}, host::{devices, view::size}, platform, tailnet::Side};

/// The port that NBD has, and those after it.
const PORT: u16 = 10809;
const PORTS: u16 = 100;
const RETRY: Duration = Duration::from_millis(200);
const NEWS: Duration = Duration::from_millis(500);
const FAREWELL: Duration = Duration::from_secs(8);
/// Of which a KVM can make a drive without another program.
pub const KINDS: [&str; 3] = ["iso", "img", "raw"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copying {
    pub sent: u64,
    /// Bytes in a second.
    pub speed: u64,
}

/// An image in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    /// `None` when the file is not there.
    pub size: Option<u64>,
    /// The machine reads it from here.
    pub served: bool,
    pub copying: Option<Copying>,
    pub problem: String,
}

enum Door {
    Here(AbortHandle),
    Tailnet(#[allow(dead_code, reason = "open until it is dropped")] Inbound<Node>),
}

impl Drop for Door {
    fn drop(&mut self) {
        if let Self::Here(task) = self {
            task.abort();
        }
    }
}

struct Served {
    agent: AgentClient,
    host: String,
    _door: Door,
}

struct Sending {
    host: String,
    now: Copying,
    task: Option<AbortHandle>,
}

#[derive(Default)]
pub struct Images {
    sizes: Mutex<HashMap<String, u64>>,
    served: Mutex<HashMap<String, Served>>,
    copies: Mutex<HashMap<String, Sending>>,
    problems: Mutex<HashMap<String, String>>,
}

fn name_of(path: &str) -> &str {
    Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path)
}

fn path_of(app: &App, name: &str) -> Option<PathBuf> {
    app.settings().images.iter().find(|p| name_of(p) == name).map(PathBuf::from)
}

fn host_of(app: &App) -> String {
    app.remote.target().map(|t| t.host.clone()).unwrap_or_default()
}

pub fn here(app: &App) -> Vec<Shown> {
    let host = host_of(app);
    let (sizes, served, copies, problems) = (lock(&app.images.sizes), lock(&app.images.served), lock(&app.images.copies), lock(&app.images.problems));
    app.settings().images.iter().map(|path| {
        let name = name_of(path);
        Shown {
            name: name.to_owned(),
            size: sizes.get(path).copied(),
            served: served.get(name).is_some_and(|s| s.host == host),
            copying: copies.get(name).filter(|c| c.host == host).map(|c| c.now.clone()),
            problem: problems.get(name).cloned().unwrap_or_default(),
        }
    }).collect()
}

/// Asks the system anew which files are there.
pub async fn look(app: &Arc<App>) {
    let all = app.settings().images;
    let sizes = spawn_blocking(move || all.into_iter().filter_map(|path| Some((fs::metadata(&path).ok().filter(fs::Metadata::is_file)?.len(), path))).map(|(size, path)| (path, size)).collect());
    if let Ok(sizes) = sizes.await {
        *lock(&app.images.sizes) = sizes;
    }
}

/// The list with these at its end. A name is there once: by it a KVM knows an
/// image.
fn with(mut all: Vec<String>, new: Vec<PathBuf>) -> Vec<String> {
    for path in new {
        let fits = path.extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_lowercase().as_str()));
        let Some(path) = path.to_str().filter(|_| fits) else { continue };
        all.retain(|old| name_of(old) != name_of(path));
        all.push(path.to_owned());
    }
    all
}

/// Adds files to the list. Those in use stay as they are.
pub async fn add(app: &Arc<App>, new: Vec<PathBuf>) {
    let new = {
        let (served, copies) = (lock(&app.images.served), lock(&app.images.copies));
        new.into_iter().filter(|p| p.to_str().is_some_and(|p| !served.contains_key(name_of(p)) && !copies.contains_key(name_of(p)))).collect()
    };
    app.change_settings(|s| s.images = with(std::mem::take(&mut s.images), new));
    look(app).await;
}

/// Takes one off the list. The file stays.
pub fn forget(app: &App, name: &str) {
    app.change_settings(|s| s.images.retain(|p| name_of(p) != name));
    lock(&app.images.problems).remove(name);
}

/// Opens the first free port that only `machine` can use.
async fn listen(address: IpAddr, machine: IpAddr, image: Image) -> io::Result<(Door, u16)> {
    let mut last = io::ErrorKind::AddrInUse.into();
    for port in PORT..PORT + PORTS {
        let listener = match TcpListener::bind(SocketAddr::new(address, port)).await {
            Ok(listener) => listener,
            Err(error) => {
                last = error;
                continue;
            }
        };
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                let Ok((stream, from)) = listener.accept().await else {
                    sleep(RETRY).await;
                    continue;
                };
                while clients.try_join_next().is_some() {}
                if from.ip().to_canonical() != machine.to_canonical() {
                    tracing::warn!(target: "images", %from, "somebody else wanted the image");
                    continue;
                }
                let _ = stream.set_nodelay(true);
                let image = image.clone();
                clients.spawn(async move { usbridge_nbd::serve(stream, &image).await });
            }
        });
        return Ok((Door::Here(task.abort_handle()), port));
    }
    Err(last)
}

async fn open(app: &App, host: &str, image: Image) -> io::Result<(Door, IpAddr, u16)> {
    let (side, machine) = app.tailnet.side(host).await?;
    match side {
        Side::Here(address) => listen(address, machine, image).await.map(|(door, port)| (door, address, port)),
        Side::Tailnet(node) => {
            let address = node.me().await.map_err(io::Error::other)?.address;
            let inbound = Inbound::new(node);
            let mut last = io::ErrorKind::AddrInUse.into();
            for port in PORT..PORT + PORTS {
                let image = image.clone();
                let serve = move |stream, from: SocketAddr| {
                    let image = image.clone();
                    async move { if from.ip() == machine { usbridge_nbd::serve(stream, &image).await } else { Err(io::ErrorKind::PermissionDenied.into()) } }
                };
                match inbound.serve_with(port, serve).await {
                    Ok(()) => return Ok((Door::Tailnet(inbound), address.into(), port)),
                    Err(error) => last = error,
                }
            }
            Err(last)
        }
    }
}

/// Whether the KVM reads `device` from a client, this one or another.
pub fn is_from_client(device: &Device) -> bool {
    device.kind == "nbd"
}

/// Gives the KVM an image to read from here.
pub async fn connect(app: &Arc<App>, agent: &AgentClient, name: &str, mode: &str) -> Result<(), String> {
    let host = host_of(app);
    if lock(&app.images.served).get(name).is_some_and(|s| s.host != host) {
        return Err(format!("“{name}” is in use by another machine. Disconnect it there first."));
    }
    let path = path_of(app, name).ok_or("This image is not in the list any more.")?;
    let image = spawn_blocking(move || Image::open(&path)).await.map_err(|e| e.to_string())?.map_err(|e| format!("“{name}” cannot be read: {e}."))?;
    let info = agent.device_info().await.map_err(|e| e.to_string())?;
    // A new port comes with it.
    let old = |d: &Device| is_from_client(d) && d.name == name;
    let (door, address, port) = open(app, &host, image).await.map_err(|e| format!("No port could be opened for the KVM: {e}."))?;
    let start = DeviceStart { port: Some(port), export_name: name.into(), read_only: true, ..devices::drive(&address.to_string(), mode) };
    let change = devices::change(&info, old, Some(start.clone()))?;
    tracing::info!(target: "images", name, %address, port, mode, "for the KVM to read");
    // Before: it is read while the KVM connects it.
    let _before = lock(&app.images.served).insert(name.to_owned(), Served { agent: agent.clone(), host, _door: door });
    devices::keep_served(name, Some(start));
    let result = match devices::apply(agent, change).await {
        Ok(after) if devices::connected(&after).any(old) => return Ok(()),
        Ok(_) => "The KVM did not connect the image. A firewall on this computer may keep it out.".to_owned(),
        Err(error) => error.to_string(),
    };
    release(app, name);
    Err(result)
}

/// It is not read any more.
pub fn release(app: &App, name: &str) {
    lock(&app.images.served).remove(name);
    devices::keep_served(name, None);
}

pub async fn disconnect(app: &Arc<App>, agent: &AgentClient, name: &str) -> Result<(), String> {
    take_away(agent, name).await?;
    release(app, name);
    Ok(())
}

async fn take_away(agent: &AgentClient, name: &str) -> Result<(), String> {
    let info = agent.device_info().await.map_err(|e| e.to_string())?;
    let change = devices::change(&info, |d| is_from_client(d) && d.name == name, None)?;
    devices::apply(agent, change).await.map(drop).map_err(|e| e.to_string())
}

/// The app is closing. A drive without its image would only hang.
pub fn finish(app: &App) {
    let served: Vec<_> = lock(&app.images.served).iter().map(|(name, s)| (name.clone(), s.agent.clone())).collect();
    let copies: Vec<_> = lock(&app.images.copies).drain().collect();
    copies.into_iter().filter_map(|(_, c)| c.task).for_each(|t| t.abort());
    app.runtime.block_on(async {
        let all = async {
            for (name, agent) in served {
                if let Err(error) = take_away(&agent, &name).await {
                    tracing::warn!(target: "images", name, error, "the KVM keeps a drive without its image");
                }
            }
        };
        let _ = timeout(FAREWELL, all).await;
    });
    lock(&app.images.served).clear();
}

fn tell(app: &Arc<App>) {
    app.on_ui(crate::pages::host::show_images);
}

/// Starts to copy an image to the KVM's card, or gives that up.
pub fn copy(app: &Arc<App>, agent: AgentClient, name: &str) {
    lock(&app.images.problems).remove(name);
    let mut copies = lock(&app.images.copies);
    if let Some(old) = copies.remove(name) {
        old.task.inspect(AbortHandle::abort);
        tracing::info!(target: "images", name, "copying was given up");
        let name = name.to_owned();
        app.runtime.spawn(async move { clean(&agent, &name).await });
        return;
    }
    copies.insert(name.to_owned(), Sending { host: host_of(app), now: Copying::default(), task: None });
    let (this, who) = (app.clone(), name.to_owned());
    let task = app.runtime.spawn(async move {
        let result = send(&this, &agent, &who).await;
        lock(&this.images.copies).remove(&who);
        if let Err(error) = result {
            tracing::warn!(target: "images", name = who, error, "not copied");
            lock(&this.images.problems).insert(who, error);
        }
        this.on_ui(|app, window| crate::pages::host::copied(app, window));
    });
    if let Some(copy) = copies.get_mut(name) {
        copy.task = Some(task.abort_handle());
    }
}

/// What is left of a copy that did not get through.
async fn clean(agent: &AgentClient, name: &str) {
    if agent.drives().await.is_ok_and(|d| d.drives.iter().any(|d| d.name == name)) {
        let _ = agent.delete_image(name).await;
    }
}

async fn send(app: &Arc<App>, agent: &AgentClient, name: &str) -> Result<(), String> {
    let path = path_of(app, name).ok_or("This image is not in the list any more.")?;
    let there = agent.drives().await.map_err(|e| e.to_string())?;
    if there.drives.iter().any(|d| d.name == name) {
        return Err("The KVM has a file with this name already.".into());
    }
    let read = |e: io::Error| format!("“{name}” cannot be read: {e}.");
    let file = tokio::fs::File::open(&path).await.map_err(read)?;
    let all = file.metadata().await.map_err(read)?.len();
    if let Ok(card) = agent.sd_card().await && card.total_bytes > 0 && card.free_bytes < all {
        return Err(format!("There is not enough room on the KVM: {} is needed, {} is free.", size(all), size(card.free_bytes)));
    }
    let sent = Arc::new(AtomicU64::new(0));
    let start = Instant::now();
    let news = async {
        loop {
            let sent = sent.load(Ordering::Relaxed);
            if let Some(copy) = lock(&app.images.copies).get_mut(name) {
                copy.now = Copying { sent, speed: (sent as f64 / start.elapsed().as_secs_f64().max(0.1)) as u64 };
            }
            tell(app);
            sleep(NEWS).await;
        }
    };
    let result = tokio::select! {
        result = agent.upload_image(name, file, all, sent.clone()) => result,
        () = news => unreachable!("it goes on forever"),
    };
    if let Err(error) = result {
        clean(agent, name).await;
        return Err(format!("Not copied to the KVM: {error}"));
    }
    Ok(())
}

/// Lets the user add files to the list.
pub fn choose(app: &Arc<App>, window: &crate::ui::AppWindow) {
    let files = platform::pick_files(window, "Disk images", &KINDS);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let new = files.await;
        if !new.is_empty() {
            add(&app, new).await;
            tell(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use tokio::{io::AsyncReadExt, net::TcpStream};

    use super::*;

    #[test]
    fn a_name_is_in_the_list_once() {
        let old = vec!["/a/one.iso".to_owned(), "/a/two.img".to_owned()];
        let new = ["/b/one.iso", "/b/three.ISO", "/b/notes.txt", "/b/none"].map(PathBuf::from).into();
        assert_eq!(with(old, new), ["/a/two.img", "/b/one.iso", "/b/three.ISO"]);
    }

    #[tokio::test]
    async fn only_the_machine_gets_the_image() {
        let file = tempfile::NamedTempFile::new().unwrap();
        fs::write(file.path(), [1; 512]).unwrap();
        let image = Image::open(file.path()).unwrap();
        let here = Ipv4Addr::LOCALHOST.into();
        for (machine, bytes) in [(here, 18), (Ipv4Addr::new(192, 0, 2, 1).into(), 0)] {
            let (door, port) = listen(here, machine, image.clone()).await.unwrap();
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            let mut hello = [0; 18];
            assert_eq!(stream.read(&mut hello).await.unwrap_or(0), bytes);
            drop(door);
        }
    }
}
