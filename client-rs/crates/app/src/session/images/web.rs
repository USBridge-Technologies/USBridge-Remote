//! A page can open no port for a KVM to read from, so an image that is chosen
//! here is copied to the KVM's card, and connected from there.

use std::{collections::HashMap, sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}}, time::Duration};

use send_wrapper::SendWrapper;
use usbridge_core::api::AgentClient;
use usbridge_rt::{AbortHandle, Instant, sleep};
use web_sys::File;

use super::{Copying, KINDS, Shown, clean, room_for};
use crate::{app::{App, lock}, platform, ui::AppWindow};

const NEWS: Duration = Duration::from_millis(500);

struct Chosen {
    file: SendWrapper<File>,
    /// The machine it was chosen for.
    host: String,
    copying: Option<(Copying, AbortHandle)>,
    problem: String,
}

#[derive(Default)]
pub struct Images(Mutex<HashMap<String, Chosen>>);

fn host_of(app: &App) -> String {
    app.remote.target().map(|t| t.host.clone()).unwrap_or_default()
}

pub fn here(app: &App) -> Vec<Shown> {
    let host = host_of(app);
    let mut all: Vec<_> = lock(&app.images.0)
        .iter()
        .filter(|(_, c)| c.host == host)
        .map(|(name, c)| Shown { name: name.clone(), size: Some(c.file.size() as u64), copying: c.copying.as_ref().map(|(now, _)| now.clone()), problem: c.problem.clone(), only_copied: true, ..Default::default() })
        .collect();
    all.sort_by(|a, b| a.name.cmp(&b.name));
    all
}

pub async fn look(_: &Arc<App>) {}

pub fn forget(app: &App, name: &str) {
    lock(&app.images.0).remove(name);
}

pub async fn connect(_: &Arc<App>, _: &AgentClient, _: &str, _: &str) -> Result<(), String> {
    Err("Copy the image to the KVM first: it cannot read it from a browser.".into())
}

pub async fn disconnect(_: &Arc<App>, _: &AgentClient, _: &str) -> Result<(), String> {
    Err("Another client has connected this image. Disconnect it there.".into())
}

/// Starts to copy an image to the KVM's card, or gives that up.
pub fn copy(app: &Arc<App>, agent: AgentClient, name: &str) {
    let mut all = lock(&app.images.0);
    let Some(chosen) = all.get_mut(name) else { return };
    chosen.problem.clear();
    if let Some((_, task)) = chosen.copying.take() {
        task.abort();
        tracing::info!(target: "images", name, "copying was given up");
        let name = name.to_owned();
        app.runtime.spawn(async move { clean(&agent, &name).await });
        return;
    }
    let (this, who, file) = (app.clone(), name.to_owned(), chosen.file.clone());
    let task = app.runtime.spawn(async move {
        match send(&this, &agent, &who, file).await {
            // From now on it is one of the KVM's.
            Ok(()) => drop(lock(&this.images.0).remove(&who)),
            Err(error) => {
                tracing::warn!(target: "images", name = who, error, "not copied");
                if let Some(chosen) = lock(&this.images.0).get_mut(&who) {
                    (chosen.copying, chosen.problem) = (None, error);
                }
            }
        }
        this.on_ui(|app, window| crate::pages::host::copied(app, window));
    });
    chosen.copying = Some((Copying::default(), task.abort_handle()));
}

async fn send(app: &Arc<App>, agent: &AgentClient, name: &str, file: SendWrapper<File>) -> Result<(), String> {
    room_for(agent, name, file.size() as u64).await?;
    let sent = Arc::new(AtomicU64::new(0));
    let mut start = None;
    let news = async {
        loop {
            let sent = sent.load(Ordering::Relaxed);
            // It is read once before anything goes out.
            if sent > 0 {
                let start = *start.get_or_insert_with(Instant::now);
                let speed = (sent as f64 / start.elapsed().as_secs_f64().max(0.5)) as u64;
                if let Some((now, _)) = lock(&app.images.0).get_mut(name).and_then(|c| c.copying.as_mut()) {
                    *now = Copying { sent, speed };
                }
            }
            app.on_ui(crate::pages::host::show_images);
            sleep(NEWS).await;
        }
    };
    let result = tokio::select! {
        result = agent.upload_image(name, file.take(), sent.clone()) => result,
        () = news => unreachable!("it goes on forever"),
    };
    if let Err(error) = result {
        clean(agent, name).await;
        return Err(format!("Not copied to the KVM: {error}"));
    }
    Ok(())
}

/// Lets the user choose files, and copies them to the KVM one after another.
pub fn choose(app: &Arc<App>, _: &AppWindow) {
    let accept = KINDS.map(|kind| format!(".{kind}")).join(",");
    let files = platform::pick(&accept, false);
    let Some(agent) = app.remote.target().and_then(|t| t.agent.clone()) else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        for file in files.await {
            let name = file.name();
            if !KINDS.iter().any(|kind| name.to_lowercase().ends_with(&format!(".{kind}"))) {
                app.notify("Choose an .iso, .img or .raw file.");
                continue;
            }
            {
                let mut all = lock(&app.images.0);
                if all.get(&name).is_some_and(|c| c.copying.is_some()) {
                    continue;
                }
                all.insert(name.clone(), Chosen { file: SendWrapper::new(file), host: host_of(&app), copying: None, problem: String::new() });
            }
            copy(&app, agent.clone(), &name);
        }
        app.on_ui(crate::pages::host::show_images);
    });
}
