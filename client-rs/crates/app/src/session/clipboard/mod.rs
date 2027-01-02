//! One clipboard for this computer and the machine, while a session lasts.

#[cfg(target_arch = "wasm32")]
mod channel;
#[cfg(target_arch = "wasm32")]
use channel::{ClipboardLine, Machine};

use std::{future::pending, io, sync::{Arc, Mutex}, time::Duration};

use tokio::sync::mpsc;
use usbridge_clipboard::{Change, Content, Event, Watch};
use usbridge_core::api::ApiError;
#[cfg(not(target_arch = "wasm32"))]
use usbridge_core::api::{AgentClient as Machine, ClipboardLine};
use usbridge_rt::{AbortHandle, Instant, sleep, sleep_until, spawn_blocking};

use crate::{app::{App, lock}, platform};

const LIMIT: u64 = 200 << 20;
/// Whoever puts something on the clipboard here for the machine.
const ME: u64 = 1;
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
/// An agent that does not answer in this time does not know the question.
const ANSWER: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    Send,
    Get,
}

struct Link {
    asks: mpsc::UnboundedSender<Ask>,
    task: AbortHandle,
}

pub struct Clipboard {
    watch: Watch,
    link: Mutex<Option<Link>>,
}

impl Default for Clipboard {
    fn default() -> Self {
        Self { watch: Watch::new(platform::clipboard(), LIMIT), link: Mutex::default() }
    }
}

/// Goes on through restarts of the stream.
pub fn start(app: &Arc<App>) {
    #[cfg(not(target_arch = "wasm32"))]
    let machine = app.remote.target().and_then(|t| t.agent.clone());
    #[cfg(target_arch = "wasm32")]
    let machine = Machine::of(app);
    let Some(machine) = machine else { return };
    let mut link = lock(&app.clipboard.link);
    if link.is_none() {
        let (asks, asked) = mpsc::unbounded_channel();
        let me = app.me();
        let share = Share {
            machine,
            watch: app.clipboard.watch.clone(),
            by_itself: Box::new({
                let me = me.clone();
                move || me.upgrade().is_some_and(|app| app.settings().clipboard_sync)
            }),
            tell: Box::new(move |text| {
                if let Some(app) = me.upgrade() {
                    app.notify(text);
                }
            }),
        };
        *link = Some(Link { asks, task: app.runtime.spawn(share.run(asked)).abort_handle() });
    }
}

pub fn stop(app: &App) {
    if let Some(link) = lock(&app.clipboard.link).take() {
        link.task.abort();
    }
}

pub fn ask(app: &Arc<App>, what: Ask) {
    let sent = lock(&app.clipboard.link).as_ref().is_some_and(|link| link.asks.send(what).is_ok());
    if !sent {
        app.notify("This machine does not share its clipboard.");
    }
}

struct Share {
    machine: Machine,
    watch: Watch,
    /// Whether changes go over without being asked for.
    by_itself: Box<dyn Fn() -> bool + Send + Sync>,
    tell: Box<dyn Fn(String) + Send + Sync>,
}

impl Share {
    async fn run(self, mut asks: mpsc::UnboundedReceiver<Ask>) {
        let mut wait = FIRST_WAIT;
        loop {
            let problem = match self.machine.clipboard().await {
                Ok(line) => {
                    wait = FIRST_WAIT;
                    let error = self.share(line, &mut asks).await.err();
                    error.map_or_else(|| "The connection to the machine's clipboard was lost.".into(), |e| e.to_string())
                }
                Err(ApiError::Unsupported) => {
                    // It may get an agent while the session lasts.
                    wait = LONGEST_WAIT;
                    "This machine does not share its clipboard.".into()
                }
                Err(error) => error.to_string(),
            };
            tracing::info!(target: "clipboard", problem, "not shared now");
            let again = sleep(wait);
            tokio::pin!(again);
            loop {
                tokio::select! {
                    () = &mut again => break,
                    ask = asks.recv() => match ask {
                        Some(_) => (self.tell)(problem.clone()),
                        None => return,
                    },
                }
            }
            wait = (wait * 2).min(LONGEST_WAIT);
        }
    }

    async fn here(&self) -> io::Result<Option<Content>> {
        let watch = self.watch.clone();
        spawn_blocking(move || watch.now()).await.map_err(io::Error::other)?
    }

    /// Whether there was something to put here.
    async fn take(&self, line: &ClipboardLine, event: Event) -> Result<bool, String> {
        let Some(content) = line.get(event, LIMIT).await.map_err(|e| e.to_string())? else { return Ok(false) };
        if content.is_empty() {
            return Ok(false);
        }
        // A page puts no files on the clipboard, but they can be downloaded.
        #[cfg(target_arch = "wasm32")]
        if let Content::Files(files) = &content {
            for file in files {
                let name = if file.is_folder { format!("{}.tar", file.name) } else { file.name.clone() };
                platform::save_download(&name, &file.data)?;
            }
            return Ok(true);
        }
        let watch = self.watch.clone();
        spawn_blocking(move || watch.put(&content, ME)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// Returns the hash the machine knows it by. What it does not take is no
    /// reason to end the connection.
    async fn give(&self, line: &mut ClipboardLine, content: &Content) -> Result<Option<String>, ApiError> {
        match line.put(content).await {
            Ok(hash) => Ok(Some(hash)),
            Err(ApiError::Refused { message, .. }) => {
                (self.tell)(format!("The clipboard was not sent: {message}"));
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    async fn answer(&self, line: &ClipboardLine, event: Option<Event>) {
        let taken = match event {
            Some(event) => self.take(line, event).await,
            None => Ok(false),
        };
        (self.tell)(match taken {
            Ok(true) => "Copied from the machine's clipboard.".into(),
            Ok(false) => "The machine's clipboard is empty, or it is not shared.".into(),
            Err(error) => format!("Could not get the clipboard: {error}"),
        });
    }

    async fn share(&self, mut line: ClipboardLine, asks: &mut mpsc::UnboundedReceiver<Ask>) -> Result<(), ApiError> {
        let mut listener = self.watch.listen(ME);
        // The newest there, for when it is asked for.
        let mut latest: Option<Event> = None;
        let mut asked: Option<Instant> = None;
        // Both sides begin by telling what they have. What was copied here
        // wins, so all that comes before the machine has it is old.
        let mut settling: Option<(String, Instant)> = None;
        if (self.by_itself)()
            && let Ok(Some(content)) = self.here().await
        {
            let hash = self.give(&mut line, &content).await?;
            line.send(&Event::request()).await?;
            settling = hash.map(|hash| (hash, Instant::now() + ANSWER));
        }
        loop {
            let deadline = asked;
            let too_late = async {
                match deadline {
                    Some(at) => sleep_until(at).await,
                    None => pending().await,
                }
            };
            tokio::select! {
                change = listener.next() => if (self.by_itself)() {
                    match change {
                        Change::Soon { files, size } => line.send(&Event::soon(files, size)).await?,
                        Change::Now(content) => {
                            self.give(&mut line, &content).await?;
                        }
                    }
                },
                event = line.next() => {
                    let Some(event) = event else { return Ok(()) };
                    if event.pending || event.is_request() {
                        continue;
                    }
                    latest = Some(event.clone());
                    let old = settling.as_ref().is_some_and(|(hash, until)| {
                        *hash == event.hash || Instant::now() < *until
                    });
                    if settling.as_ref().is_some_and(|(hash, until)| *hash == event.hash || Instant::now() >= *until) {
                        settling = None;
                    }
                    if asked.take().is_some() {
                        self.answer(&line, Some(event)).await;
                    } else if cfg!(target_arch = "wasm32") && event.kind == "file" {
                        // Downloads only for somebody who wants them.
                        if !old && (self.by_itself)() {
                            (self.tell)("Files were copied on the machine. Get its clipboard to download them.".into());
                        }
                    } else if !old && (self.by_itself)()
                        && let Err(error) = self.take(&line, event).await
                    {
                        tracing::warn!(target: "clipboard", error, "nothing was put on the clipboard");
                    }
                }
                ask = asks.recv() => match ask {
                    None => return Ok(()),
                    Some(Ask::Get) => {
                        line.send(&Event::request()).await?;
                        asked = Some(Instant::now() + ANSWER);
                    }
                    Some(Ask::Send) => match self.here().await {
                        Ok(Some(content)) => if self.give(&mut line, &content).await?.is_some() {
                            (self.tell)("Sent to the machine's clipboard.".into());
                        },
                        Ok(None) => (self.tell)("The clipboard is empty.".into()),
                        Err(error) => (self.tell)(format!("Could not read the clipboard: {error}")),
                    },
                },
                () = too_late => {
                    asked = None;
                    self.answer(&line, latest.clone()).await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use axum::{Router, body::Bytes, extract::{Path, State, WebSocketUpgrade, ws::{Message, WebSocket}}, routing::{get, put}};
    use usbridge_clipboard::{Memory, Raw};

    use super::*;

    /// An agent with a clipboard of one text, as the real one shares it.
    #[derive(Clone, Default)]
    struct There(Arc<Mutex<(Memory, Vec<u8>)>>);

    impl There {
        fn text(&self) -> String {
            match lock(&self.0).0.get() {
                Some(Raw::Text(text)) => text,
                _ => String::new(),
            }
        }

        async fn serve(self, mut socket: WebSocket) {
            let tell = |text: String| {
                let event = Event::of(&Content::Text(text), |_| Ok::<_, ()>(String::new())).unwrap();
                Message::text(serde_json::to_string(&event).unwrap())
            };
            socket.send(tell(self.text())).await.unwrap();
            while let Some(Ok(message)) = socket.recv().await {
                let Message::Text(text) = message else { continue };
                let event: Event = serde_json::from_str(&text).unwrap();
                if event.is_request() {
                    socket.send(tell(self.text())).await.unwrap();
                } else if event.kind == "text" {
                    lock(&self.0).0.copy(Raw::Text(event.text));
                }
            }
        }
    }

    async fn until(what: &str, done: impl Fn() -> bool) {
        for _ in 0..250 {
            if done() {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("never: {what}");
    }

    #[tokio::test]
    async fn what_was_copied_here_wins_and_then_the_newest() {
        usbridge_core::init_tls();
        let there = There::default();
        lock(&there.0).0.copy(Raw::Text("old there".into()));
        let router = Router::new()
            .route("/api/clipboard/ws", get(async |State(there): State<There>, upgrade: WebSocketUpgrade| upgrade.on_upgrade(|socket| there.serve(socket))))
            .route("/api/clipboard/blob/{id}", put(async |State(there): State<There>, Path(id): Path<String>, body: Bytes| {
                assert_eq!(id.len(), 32);
                lock(&there.0).1 = body.to_vec();
            }))
            .with_state(there.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let agent = Machine::new(&listener.local_addr().unwrap().to_string(), "key");
        tokio::spawn(async move { axum::serve(listener, router).await });

        let (here, told, by_itself) = (Memory::default(), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(true)));
        here.copy(Raw::Text("copied here".into()));
        let share = Share {
            machine: agent,
            watch: Watch::new(Box::new(here.clone()), LIMIT),
            by_itself: Box::new({
                let on = by_itself.clone();
                move || on.load(Ordering::Relaxed)
            }),
            tell: Box::new({
                let told = told.clone();
                move |text| lock(&told).push(text)
            }),
        };
        let (asks, asked) = mpsc::unbounded_channel();
        tokio::spawn(share.run(asked));
        until("the machine has it", || there.text() == "copied here").await;
        sleep(Duration::from_millis(100)).await;
        assert_eq!(here.get(), Some(Raw::Text("copied here".into())), "not what was there before");
        here.copy(Raw::Text("later".into()));
        until("a change goes over", || there.text() == "later").await;
        here.copy(Raw::Image(b"png".to_vec()));
        until("a picture goes beside it", || lock(&there.0).1 == b"png").await;

        by_itself.store(false, Ordering::Relaxed);
        here.copy(Raw::Text("mine".into()));
        lock(&there.0).0.copy(Raw::Text("theirs".into()));
        sleep(Duration::from_millis(700)).await;
        assert_eq!(there.text(), "theirs");
        asks.send(Ask::Get).unwrap();
        until("it is fetched", || here.get() == Some(Raw::Text("theirs".into()))).await;
        here.copy(Raw::Text("mine".into()));
        asks.send(Ask::Send).unwrap();
        until("it is sent", || there.text() == "mine").await;
        until("both are told of", || lock(&told).len() == 2).await;
    }
}
