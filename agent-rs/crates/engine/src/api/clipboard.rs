//! One clipboard for the client and this computer. News goes over a
//! connection that stays open; pictures and files go beside it.

use std::{collections::VecDeque, fs, io, path::PathBuf, sync::{Arc, Mutex}, time::{Duration, Instant}};

use axum::{Extension, body::{Body, Bytes}, extract::{Path, State, WebSocketUpgrade, ws::{Message, WebSocket}}, http::{StatusCode, header}, response::{IntoResponse, Response}};
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tempfile::TempDir;
use tokio::{io::{AsyncWriteExt, BufReader}, net::TcpStream, time::{Instant as Tick, interval_at, sleep}};
use tokio_util::codec::{Framed, LengthDelimitedCodec};
use usbridge_agent_admin::types::Caps;
use usbridge_clipboard::{Change, Clipboard, Content, Watch, decode, encode};

use super::{Api, guard::Caller, input::{PING, SILENCE, new_owner}, reply::fail};
use crate::{Engine, engine::lock};

/// For the other side to fetch what it was told of.
const LASTS: Duration = Duration::from_secs(600);
const USUAL_LIMIT: u64 = 200 << 20;
/// Nobody fills the disk with things nobody fetches.
const MOST: usize = 16;
/// What fits into one message of a browser.
const LONGEST: usize = u16::MAX as usize;

/// What a client and the agent tell each other.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Event {
    /// `text`, `image` or `file`; or `request`, to be told what is there now.
    kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    text: String,
    hash: String,
    #[serde(skip_serializing_if = "is_zero")]
    size: u64,
    #[serde(skip_serializing_if = "String::is_empty")]
    file_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    mime_type: String,
    /// Where the content waits, unless it is text.
    #[serde(skip_serializing_if = "String::is_empty")]
    blob_id: String,
    /// Files are being read: more follows.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pending: bool,
    #[serde(skip_serializing_if = "is_zero")]
    file_count: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Pictures and files on their way.
#[derive(Default)]
struct Blobs {
    folder: Option<TempDir>,
    waiting: VecDeque<(String, Instant)>,
}

impl Blobs {
    fn path(&mut self, id: &str) -> io::Result<PathBuf> {
        if self.folder.is_none() {
            self.folder = Some(tempfile::Builder::new().prefix("usbridge-clipboard-").tempdir()?);
        }
        let is_id = id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        self.folder.as_ref().filter(|_| is_id).map(|f| f.path().join(id)).ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }

    /// Those too old, and the oldest of too many.
    fn clean(&mut self) {
        while self.waiting.len() > MOST || self.waiting.front().is_some_and(|(_, since)| since.elapsed() >= LASTS) {
            if let Some((id, _)) = self.waiting.pop_front()
                && let Ok(path) = self.path(&id)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}

pub(crate) struct Shared {
    watch: Watch,
    blobs: Mutex<Blobs>,
    limit: u64,
}

impl Shared {
    pub fn new(clipboard: Box<dyn Clipboard>, limit: u64) -> Self {
        let limit = if limit == 0 { USUAL_LIMIT } else { limit };
        Self { watch: Watch::new(clipboard, limit), blobs: Mutex::default(), limit }
    }

    /// For somebody to fetch later.
    fn keep(&self, data: &[u8]) -> io::Result<String> {
        let mut id = [0; 16];
        rand::thread_rng().fill_bytes(&mut id);
        let id = hex::encode(id);
        let path = lock(&self.blobs).path(&id)?;
        fs::write(path, data)?;
        self.kept(id.clone());
        Ok(id)
    }

    fn kept(&self, id: String) {
        let mut blobs = lock(&self.blobs);
        blobs.waiting.push_back((id, Instant::now()));
        blobs.clean();
    }

    fn take(&self, id: &str) -> io::Result<Vec<u8>> {
        let mut blobs = lock(&self.blobs);
        let path = blobs.path(id)?;
        blobs.waiting.retain(|(waiting, _)| waiting != id);
        drop(blobs);
        let data = fs::read(&path)?;
        fs::remove_file(path)?;
        Ok(data)
    }

    fn event(&self, content: &Content) -> io::Result<Event> {
        let mut event = Event { kind: content.kind().into(), hash: content.hash(), size: content.size(), ..Default::default() };
        match content {
            Content::Text(text) => event.text = text.clone(),
            Content::Image(png) => {
                event.mime_type = "image/png".into();
                event.blob_id = self.keep(png)?;
            }
            Content::Files(files) => {
                let all = encode(files);
                event.size = all.len() as u64;
                event.file_name = files.first().map(|f| f.name.clone()).unwrap_or_default();
                event.blob_id = self.keep(&all)?;
            }
        }
        Ok(event)
    }

    fn content(&self, event: Event) -> io::Result<Option<Content>> {
        Ok(match event.kind.as_str() {
            "text" => Some(Content::Text(event.text)),
            "image" => Some(Content::Image(self.take(&event.blob_id)?)),
            "file" => Some(Content::Files(decode(&self.take(&event.blob_id)?)?)),
            // Newer clients may know more.
            _ => None,
        })
    }
}

/// Unlike other requests, the signature is without the body: that is large.
pub(super) async fn put(State(api): State<Arc<Api>>, Path(id): Path<String>, body: Body) -> Response {
    let shared = &api.engine.clipboard;
    let Ok(path) = lock(&shared.blobs).path(&id) else { return fail(StatusCode::BAD_REQUEST, "invalid_request", "") };
    let save = async {
        let mut file = tokio::fs::File::create_new(&path).await?;
        let (mut body, mut size) = (body.into_data_stream(), 0);
        while let Some(part) = body.next().await {
            let part: Bytes = part.map_err(io::Error::other)?;
            size += part.len() as u64;
            if size > shared.limit {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            file.write_all(&part).await?;
        }
        file.flush().await
    };
    match save.await {
        Ok(()) => {
            shared.kept(id);
            let engine = api.engine.clone();
            tokio::spawn(async move {
                sleep(LASTS).await;
                lock(&engine.clipboard.blobs).clean();
            });
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => fail(StatusCode::CONFLICT, "exists", ""),
        Err(error) => {
            let _ = fs::remove_file(path);
            fail(if error.kind() == io::ErrorKind::FileTooLarge { StatusCode::PAYLOAD_TOO_LARGE } else { StatusCode::BAD_REQUEST }, "upload_failed", &error.to_string())
        }
    }
}

pub(super) async fn get(State(api): State<Arc<Api>>, Path(id): Path<String>) -> Response {
    let path = lock(&api.engine.clipboard.blobs).path(&id);
    let read = tokio::task::spawn_blocking(move || fs::read(path?)).await.map_err(io::Error::other).flatten();
    match read {
        Ok(data) => ([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response(),
        Err(_) => fail(StatusCode::NOT_FOUND, "not_found", ""),
    }
}

pub(super) async fn socket(State(api): State<Arc<Api>>, Extension(caller): Extension<Caller>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(async move |socket| share(&api.engine, &Rights { engine: &api.engine, caller: Some(&caller) }, Line::Socket(socket)).await)
}

/// What a browser sends through the streamer. The streamer knows whether the
/// guest may do it at all, but does not say who it is.
pub async fn share_with_browser(engine: &Arc<Engine>, line: Framed<BufReader<TcpStream>, LengthDelimitedCodec>) {
    share(engine, &Rights { engine, caller: None }, Line::Bridge(line)).await;
}

/// The way to a client.
enum Line {
    Socket(WebSocket),
    Bridge(Framed<BufReader<TcpStream>, LengthDelimitedCodec>),
}

impl Line {
    /// Nothing if it was only a sign of life; None if the client left.
    async fn next(&mut self) -> Option<String> {
        match self {
            Self::Socket(socket) => Some(match socket.recv().await?.ok()? {
                Message::Text(text) => text.to_string(),
                _ => String::new(),
            }),
            Self::Bridge(line) => Some(String::from_utf8_lossy(&line.next().await?.ok()?).into_owned()),
        }
    }

    async fn send(&mut self, event: &Event) -> bool {
        let text = serde_json::to_string(event).expect("plain data");
        match self {
            Self::Socket(socket) => socket.send(Message::text(text)).await.is_ok(),
            Self::Bridge(_) if text.len() > LONGEST => {
                tracing::warn!(target: "clipboard", "the text is too long for a browser");
                true
            }
            Self::Bridge(line) => line.send(Bytes::from(text)).await.is_ok(),
        }
    }

    /// The streamer looks after its own connections.
    async fn is_alive(&mut self, seen: Instant) -> bool {
        match self {
            Self::Socket(socket) => seen.elapsed() <= SILENCE && socket.send(Message::Ping(Bytes::new())).await.is_ok(),
            Self::Bridge(_) => true,
        }
    }
}

/// What a client may do now; it can change at any time.
struct Rights<'a> {
    engine: &'a Engine,
    /// None if nobody knows who it is.
    caller: Option<&'a Caller>,
}

impl Rights<'_> {
    fn may_ever(&self, caps: Caps) -> bool {
        self.caller.map_or_else(|| self.engine.access.everybody_may(caps), |c| c.still_may(self.engine, caps))
    }

    fn has(&self, caps: Caps) -> bool {
        self.engine.config().clipboard_sync_enabled && self.may_ever(caps)
    }

    fn may(&self, way: Caps, kind: &str) -> bool {
        let may = self.has(if kind == "file" { way | Caps::FILES } else { way });
        if !may && let Some(Caller(Some(guest))) = self.caller {
            let way = if way == Caps::CLIPBOARD_IN { "client_to_host" } else { "host_to_client" };
            self.engine.access.note("clipboard_blocked", &guest.share_id, &format!("{way}_{kind}"));
        }
        may
    }
}

/// Reads the clipboard now, or tells of what has changed.
async fn tell(engine: &Arc<Engine>, rights: &Rights<'_>, change: Option<Change>) -> Option<Event> {
    let content = match change {
        Some(Change::Soon { files, size }) => {
            let event = Event { kind: "file".into(), pending: true, file_count: files as u64, size, ..Default::default() };
            // The refusal is noted when the files come.
            return rights.has(Caps::CLIPBOARD_OUT | Caps::FILES).then_some(event);
        }
        Some(Change::Now(content)) => content,
        None => {
            let engine = engine.clone();
            let now = tokio::task::spawn_blocking(move || engine.clipboard.watch.now()).await.ok()?;
            Arc::new(now.inspect_err(|error| tracing::warn!(target: "clipboard", %error, "not readable")).ok()??)
        }
    };
    if !rights.may(Caps::CLIPBOARD_OUT, content.kind()) {
        return None;
    }
    let engine = engine.clone();
    let event = tokio::task::spawn_blocking(move || engine.clipboard.event(&content)).await.ok()?;
    event.inspect_err(|error| tracing::warn!(target: "clipboard", %error, "this stays here")).ok()
}

async fn share(engine: &Arc<Engine>, rights: &Rights<'_>, mut line: Line) {
    let who = new_owner();
    let mut listener = engine.clipboard.watch.listen(who);
    let mut ping = interval_at(Tick::now() + PING, PING);
    let mut seen = Instant::now();
    // What changed while nobody was connected.
    let mut event = if rights.has(Caps::CLIPBOARD_OUT) { tell(engine, rights, None).await } else { None };
    loop {
        if let Some(event) = event.take()
            && !line.send(&event).await
        {
            return;
        }
        tokio::select! {
            change = listener.next() => event = tell(engine, rights, Some(change)).await,
            text = line.next() => {
                let Some(text) = text else { return };
                seen = Instant::now();
                if text.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Event>(&text) {
                    Ok(Event { pending: true, .. }) => {}
                    Ok(asked) if asked.kind == "request" => event = tell(engine, rights, None).await,
                    Ok(new) if rights.may(Caps::CLIPBOARD_IN, &new.kind) => {
                        let engine = engine.clone();
                        let done = tokio::task::spawn_blocking(move || {
                            let shared = &engine.clipboard;
                            shared.content(new)?.map_or(Ok(()), |content| shared.watch.put(&content, who))
                        });
                        if let Err(error) = done.await.map_err(io::Error::other).flatten() {
                            tracing::warn!(target: "clipboard", %error, "nothing was put on the clipboard");
                        }
                    }
                    Ok(_) => {}
                    Err(error) => tracing::debug!(target: "clipboard", %error, "not understood"),
                }
            }
            _ = ping.tick() => {
                if !(rights.may_ever(Caps::CLIPBOARD_IN) || rights.may_ever(Caps::CLIPBOARD_OUT)) || !line.is_alive(seen).await {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio_tungstenite::tungstenite::Message;
    use usbridge_agent_admin::types::Policy;
    use usbridge_clipboard::{File, Memory, Raw};

    use super::{super::tests::{Socket, headers, open}, *};
    use crate::{engine::{Desk, tests::engine_with}, serve};

    async fn next(socket: &mut Socket) -> Event {
        let wait = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
                    return serde_json::from_str(&text).unwrap();
                }
            }
        });
        wait.await.expect("an event")
    }

    async fn send(socket: &mut Socket, event: Event) {
        socket.send(Message::text(serde_json::to_string(&event).unwrap())).await.unwrap();
    }

    async fn until(done: impl Fn() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("it never happened");
    }

    #[tokio::test]
    async fn goes_both_ways_as_far_as_allowed() {
        let folder = tempfile::tempdir().unwrap();
        let memory = Memory::default();
        memory.copy(Raw::Text("was here".into()));
        let engine = engine_with(folder.path(), Desk { clipboard: Box::new(memory.clone()), ..Desk::none() });
        tokio::spawn(serve::api(engine.clone()));
        let host = engine.bound().wait_for(Option::is_some).await.unwrap().unwrap().to_string();
        let share = engine.create_share("", "Anna", Policy { caps: Caps::VIEW | Caps::CLIPBOARD_OUT, ..Default::default() }, 0, false).unwrap();
        let key = engine.config().master_key;
        let mut owner = open(&host, "/api/clipboard/ws", &key, "").await;
        let mut guest = open(&host, "/api/clipboard/ws", &share.local_secret, &share.id).await;
        assert_eq!(next(&mut owner).await.text, "was here");
        assert_eq!(next(&mut guest).await.text, "was here");

        // Files go beside the connection, larger ones than a usual request.
        let files = [File { name: "a.bin".into(), data: vec![7; 9 << 20], is_folder: false }];
        let http = reqwest::Client::new();
        let path = format!("/api/clipboard/blob/{}", "ab".repeat(16));
        let upload = |key: &str, data: Vec<u8>| http.put(format!("http://{host}{path}")).headers(headers(key, "", "PUT", &path)).body(data).send();
        assert_eq!(upload("wrong", Vec::new()).await.unwrap().status(), 401);
        assert_eq!(upload(&key, encode(&files)).await.unwrap().status(), 204);
        assert_eq!(upload(&key, Vec::new()).await.unwrap().status(), 409);
        send(&mut owner, Event { kind: "file".into(), blob_id: "ab".repeat(16), ..Default::default() }).await;
        until(|| matches!(memory.get(), Some(Raw::Files(paths)) if fs::read(&paths[0]).is_ok_and(|d| d == files[0].data))).await;

        // The guest may have text only, and may not put anything here.
        send(&mut guest, Event { kind: "text".into(), text: "mine".into(), ..Default::default() }).await;
        memory.copy(Raw::Text("later".into()));
        assert_eq!(next(&mut guest).await.text, "later", "and no word of the files");
        assert_eq!(next(&mut owner).await.text, "later");

        memory.copy(Raw::Image(b"png".to_vec()));
        let event = next(&mut owner).await;
        assert_eq!((event.kind.as_str(), event.size), ("image", 3));
        let path = format!("/api/clipboard/blob/{}", event.blob_id);
        let get = http.get(format!("http://{host}{path}")).headers(headers(&key, "", "GET", &path)).send().await.unwrap();
        assert_eq!(get.bytes().await.unwrap(), &b"png"[..]);
        assert_eq!(event.hash, crypto_hash(b"imagepng"));

        engine.change(|c| c.clipboard_sync_enabled = false).unwrap();
        send(&mut owner, Event { kind: "text".into(), text: "off".into(), ..Default::default() }).await;
        send(&mut owner, Event { kind: "request".into(), ..Default::default() }).await;
        sleep(Duration::from_millis(200)).await;
        assert_eq!(memory.get(), Some(Raw::Image(b"png".to_vec())));
    }

    fn crypto_hash(data: &[u8]) -> String {
        use sha2::Digest;
        hex::encode(sha2::Sha256::digest(data))
    }

    #[test]
    fn only_so_much_waits() {
        let shared = Shared::new(Box::new(Memory::default()), 100);
        let ids: Vec<_> = (0..=MOST).map(|n| shared.keep(&[n as u8]).unwrap()).collect();
        assert!(shared.take(&ids[0]).is_err());
        assert_eq!(shared.take(&ids[1]).unwrap(), [1]);
        assert!(shared.take(&ids[1]).is_err() && shared.take("../../etc/passwd").is_err());
    }
}
