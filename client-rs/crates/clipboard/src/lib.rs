//! The clipboard of this computer: read, written and watched for changes.

mod content;
mod wire;
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "linux", path = "linux.rs")]
mod platform;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod dib;

use std::{io, path::PathBuf, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::Duration};

use tempfile::TempDir;
use tokio::sync::broadcast;

pub use content::{Content, File, decode, encode};
pub use wire::Event;

/// Where every look starts a program, there are fewer of them.
const EACH: Duration = Duration::from_millis(if cfg!(target_os = "linux") { 800 } else { 300 });
/// Somebody may still be copying from an older one.
const KEEP_FOLDERS: usize = 3;

/// As the system has it: files are only named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Raw {
    Text(String),
    Image(Vec<u8>),
    Files(Vec<PathBuf>),
}

pub trait Clipboard: Send {
    /// Another one after every change.
    fn stamp(&mut self) -> io::Result<u64>;
    fn read(&mut self) -> io::Result<Option<Raw>>;
    fn write(&mut self, what: &Raw) -> io::Result<()>;
}

/// The one of this computer. Android gives it to the app's activity only,
/// and the app of iOS has its own.
#[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
pub fn real() -> Box<dyn Clipboard> {
    Box::new(platform::System::default())
}

#[derive(Debug, Clone)]
pub enum Change {
    /// Files take a while: this comes first.
    Soon { files: usize, size: u64 },
    Now(Arc<Content>),
}

struct State {
    clipboard: Box<dyn Clipboard>,
    watched: bool,
    /// What was put here last, and by whom.
    ours: Option<(u64, String, u64)>,
    folders: Vec<TempDir>,
}

struct Shared {
    state: Mutex<State>,
    changes: broadcast::Sender<(Option<u64>, Change)>,
    limit: u64,
}

/// Several may listen. Nobody hears of what they have put here themselves.
#[derive(Clone)]
pub struct Watch(Arc<Shared>);

pub struct Listener {
    who: u64,
    changes: broadcast::Receiver<(Option<u64>, Change)>,
}

impl Listener {
    pub async fn next(&mut self) -> Change {
        loop {
            match self.changes.recv().await {
                Ok((by, change)) if by != Some(self.who) => return change,
                // Only the newest counts anyway.
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
            }
        }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn load(&self, raw: Raw) -> io::Result<Option<Content>> {
        let content = match raw {
            Raw::Text(text) => Content::Text(text),
            Raw::Image(png) => Content::Image(png),
            Raw::Files(paths) => Content::Files(content::load(&paths, self.limit)?),
        };
        Ok(Some(content).filter(|c| !c.is_empty() && c.size() <= self.limit))
    }
}

impl Watch {
    /// More than `limit` bytes go neither way.
    pub fn new(clipboard: Box<dyn Clipboard>, limit: u64) -> Self {
        let state = State { clipboard, watched: false, ours: None, folders: Vec::new() };
        Self(Arc::new(Shared { state: Mutex::new(state), changes: broadcast::Sender::new(4), limit }))
    }

    /// Nobody looks at the clipboard while nobody listens.
    pub fn listen(&self, who: u64) -> Listener {
        let changes = self.0.changes.subscribe();
        let mut state = self.0.state();
        if !state.watched {
            state.watched = true;
            // What is there already is for `now`.
            let seen = state.clipboard.stamp().ok();
            let shared = self.0.clone();
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::spawn(move || {
                let mut look = Look { seen, told: None };
                while look.goes_on(&shared) {
                    std::thread::sleep(EACH);
                }
            });
            // A page has one thread, and each look is short.
            #[cfg(target_arch = "wasm32")]
            usbridge_rt::spawn(async move {
                let mut look = Look { seen, told: None };
                while look.goes_on(&shared) {
                    usbridge_rt::sleep(EACH).await;
                }
            });
        }
        Listener { who, changes }
    }

    /// What is there now. Slow: not for the async threads.
    pub fn now(&self) -> io::Result<Option<Content>> {
        let raw = self.0.state().clipboard.read()?;
        raw.map_or(Ok(None), |raw| self.0.load(raw))
    }

    /// Slow: not for the async threads.
    pub fn put(&self, content: &Content, by: u64) -> io::Result<()> {
        if content.is_empty() || content.size() > self.0.limit {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the clipboard takes neither nothing nor too much"));
        }
        let (raw, folder) = match content {
            Content::Text(text) => (Raw::Text(text.clone()), None),
            Content::Image(png) => (Raw::Image(png.clone()), None),
            Content::Files(files) => {
                let folder = tempfile::Builder::new().prefix("usbridge-clip-").tempdir()?;
                (Raw::Files(content::store(files, folder.path())?), Some(folder))
            }
        };
        let mut state = self.0.state();
        state.clipboard.write(&raw)?;
        state.ours = Some((state.clipboard.stamp()?, content.hash(), by));
        state.folders.extend(folder);
        let old = state.folders.len().saturating_sub(KEEP_FOLDERS);
        state.folders.drain(..old);
        Ok(())
    }
}

/// What was there when it was last looked at.
struct Look {
    seen: Option<u64>,
    told: Option<u64>,
}

impl Look {
    /// Tells of what has changed since. False once nobody listens.
    fn goes_on(&mut self, shared: &Shared) -> bool {
        let (stamp, raw, ours) = {
            let mut state = shared.state();
            if shared.changes.receiver_count() == 0 {
                state.watched = false;
                return false;
            }
            let Ok(stamp) = state.clipboard.stamp() else { return true };
            if self.seen == Some(stamp) {
                return true;
            }
            match state.clipboard.read() {
                Ok(raw) => (stamp, raw, state.ours.clone()),
                // Another program is just writing: the next time, then.
                Err(error) => {
                    tracing::debug!(target: "clipboard", %error, "not readable now");
                    return true;
                }
            }
        };
        let by = ours.as_ref().filter(|(at, ..)| *at == stamp).map(|(.., by)| *by);
        if let Some(Raw::Files(paths)) = &raw
            && self.told != Some(stamp)
        {
            self.told = Some(stamp);
            let size = paths.iter().filter_map(|p| p.metadata().ok()).filter(std::fs::Metadata::is_file).map(|m| m.len()).sum();
            let _ = shared.changes.send((by, Change::Soon { files: paths.len(), size }));
        }
        self.seen = Some(stamp);
        match raw.map_or(Ok(None), |raw| shared.load(raw)) {
            Ok(Some(content)) => {
                // Some systems count a write late.
                let by = by.or_else(|| ours.filter(|(_, hash, _)| *hash == content.hash()).map(|(.., by)| by));
                let _ = shared.changes.send((by, Change::Now(Arc::new(content))));
            }
            Ok(None) => {}
            Err(error) => tracing::warn!(target: "clipboard", %error, "this stays here"),
        }
        true
    }
}

/// A clipboard nobody else sees, for tests.
#[derive(Default, Clone)]
pub struct Memory(Arc<Mutex<(u64, Option<Raw>)>>);

impl Memory {
    pub fn get(&self) -> Option<Raw> {
        self.0.lock().expect("nobody panics here").1.clone()
    }

    pub fn copy(&self, what: Raw) {
        let mut memory = self.0.lock().expect("nobody panics here");
        *memory = (memory.0 + 1, Some(what));
    }
}

impl Clipboard for Memory {
    fn stamp(&mut self) -> io::Result<u64> {
        Ok(self.0.lock().expect("nobody panics here").0)
    }
    fn read(&mut self) -> io::Result<Option<Raw>> {
        Ok(self.get())
    }
    fn write(&mut self, what: &Raw) -> io::Result<()> {
        self.copy(what.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tokio::time::timeout;

    use super::*;

    const SOON: Duration = Duration::from_secs(5);

    async fn next(listener: &mut Listener) -> Change {
        timeout(SOON, listener.next()).await.expect("a change")
    }

    async fn text(listener: &mut Listener) -> String {
        match next(listener).await {
            Change::Now(content) => match &*content {
                Content::Text(text) => text.clone(),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn everybody_hears_but_the_one_who_did_it() {
        let memory = Memory::default();
        memory.copy(Raw::Text("old".into()));
        let watch = Watch::new(Box::new(memory.clone()), 1000);
        let (mut one, mut two) = (watch.listen(1), watch.listen(2));
        assert_eq!(watch.now().unwrap(), Some(Content::Text("old".into())));
        watch.put(&Content::Text("from one".into()), 1).unwrap();
        assert_eq!(text(&mut two).await, "from one");
        memory.copy(Raw::Text("from here".into()));
        assert_eq!(text(&mut two).await, "from here");
        assert_eq!(text(&mut one).await, "from here", "and not its own");
        memory.copy(Raw::Text("x".repeat(1001)));
        thread::sleep(EACH * 3);
        memory.copy(Raw::Text("short".into()));
        assert_eq!(text(&mut one).await, "short");
        assert!(watch.put(&Content::Text(String::new()), 1).is_err() && watch.put(&Content::Image(vec![0; 1001]), 1).is_err());
    }

    #[tokio::test]
    async fn files_are_announced_and_put_down_here() {
        let memory = Memory::default();
        let watch = Watch::new(Box::new(memory.clone()), 1000);
        let mut listener = watch.listen(1);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.txt");
        std::fs::write(&path, b"abc").unwrap();
        memory.copy(Raw::Files(vec![path]));
        assert!(matches!(next(&mut listener).await, Change::Soon { files: 1, size: 3 }));
        let Change::Now(content) = next(&mut listener).await else { panic!() };
        assert_eq!(*content, Content::Files(vec![File { name: "a.txt".into(), data: b"abc".into(), is_folder: false }]));
        let mut folders = Vec::new();
        for _ in 0..=KEEP_FOLDERS {
            watch.put(&content, 1).unwrap();
            let Some(Raw::Files(paths)) = memory.get() else { panic!() };
            assert_eq!(std::fs::read(&paths[0]).unwrap(), b"abc");
            folders.push(paths[0].clone());
        }
        assert!(!folders[0].exists() && folders[1].exists(), "old ones go away");
    }

    #[test]
    fn nobody_looks_while_nobody_listens() {
        let watch = Watch::new(Box::new(Memory::default()), 10);
        drop(watch.listen(1));
        thread::sleep(EACH * 3);
        assert!(!watch.0.state().watched);
        let _listener = watch.listen(1);
        assert!(watch.0.state().watched);
    }
}
