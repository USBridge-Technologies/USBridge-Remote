//! A newer agent takes the place of this one. Only what USBridge signed is
//! ever put there.

mod put;

use std::{cmp::Ordering, env, fs, io, path::{Path, PathBuf}, sync::{Arc, Mutex}, time::Duration};

use chrono::Utc;
use usbridge_agent_admin::types::{AgentUpdate, Release};

use crate::{Engine, cloud::{CloudError, OwnRelease}, download::{self, DownloadError}, engine::lock};
pub use put::put_from;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const FIRST: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// Somebody is watching the screen.
const LATER: Duration = Duration::from_secs(5 * 60);
/// One that did not work is not tried over and over.
const AGAIN: i64 = 6 * 60 * 60;

#[derive(Debug, thiserror::Error)]
pub enum RenewError {
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error("first look for a newer version")]
    NothingFound,
    #[error("this agent was not installed, so it cannot be replaced")]
    NotInstalled,
    #[error("the new version could not be put in place: {0}")]
    Place(#[from] io::Error),
}

type Result<T, E = RenewError> = std::result::Result<T, E>;

/// Where the agent is on this computer.
#[derive(Debug, Clone, Default)]
pub struct Home {
    /// Empty if nothing is to be replaced.
    pub program: PathBuf,
    /// The older agent keeps its choice there, too.
    pub notes: PathBuf,
}

impl Home {
    pub fn real() -> Self {
        // The program inside an AppImage is only a view of it.
        let program = env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| env::current_exe().ok()).unwrap_or_default();
        Self { program: fs::canonicalize(&program).map_or(program, |p| plain(&p)), notes: dirs::config_dir().unwrap_or_default().join("USBridge") }
    }
}

/// Without the prefix Windows puts before a full path, which not every
/// program understands.
fn plain(path: &Path) -> PathBuf {
    path.to_str().and_then(|p| p.strip_prefix(r"\\?\")).filter(|p| !p.starts_with("UNC")).map_or_else(|| path.to_owned(), PathBuf::from)
}

pub struct Renewal {
    home: Home,
    state: Mutex<AgentUpdate>,
    found: Mutex<Option<OwnRelease>>,
    ready: Mutex<Option<PathBuf>>,
}

impl Renewal {
    pub fn new(home: Home) -> Self {
        Self { home, state: Mutex::default(), found: Mutex::default(), ready: Mutex::default() }
    }

    fn channel_file(&self) -> PathBuf {
        self.home.notes.join("agent-update-channel")
    }

    fn tries_file(&self) -> PathBuf {
        self.home.notes.join("agent-update-attempt")
    }

    pub fn tests(&self) -> bool {
        fs::read_to_string(self.channel_file()).is_ok_and(|c| c.trim() == "test")
    }

    pub fn set_tests(&self, tests: bool) -> io::Result<()> {
        if tests {
            fs::create_dir_all(&self.home.notes)?;
            return fs::write(self.channel_file(), "test");
        }
        match fs::remove_file(self.channel_file()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn state(&self) -> AgentUpdate {
        lock(&self.state).clone()
    }

    /// Notes that it is tried now, unless it was tried not long ago.
    fn may_try(&self, version: &str, now: i64) -> bool {
        let last = fs::read_to_string(self.tries_file()).unwrap_or_default();
        let before = last.trim().split_once('\n').filter(|(tried, _)| *tried == version).and_then(|(_, when)| when.trim().parse::<i64>().ok());
        if before.is_some_and(|when| (0..AGAIN).contains(&(now - when))) {
            return false;
        }
        let noted = fs::create_dir_all(&self.home.notes).and_then(|()| fs::write(self.tries_file(), format!("{version}\n{now}\n")));
        // Without a note it would be tried after every start.
        noted.is_ok()
    }
}

/// The numbers in a version or in the name of a release:
/// `test-agent-3.2.109-abc`.
pub fn numbers(name: &str) -> Vec<u32> {
    let groups = name.split(|c: char| !c.is_ascii_digit() && c != '.').map(|g| g.trim_matches('.'));
    groups.filter(|g| g.contains('.')).map(|g| g.split('.').map(|n| n.parse().unwrap_or(0)).collect()).next().unwrap_or_default()
}

pub fn compare(one: &str, other: &str) -> Ordering {
    let (mut one, mut other) = (numbers(one), numbers(other));
    let length = one.len().max(other.len());
    one.resize(length, 0);
    other.resize(length, 0);
    one.cmp(&other)
}

/// Releases were once called by their date.
fn is_date(version: &[u32]) -> bool {
    version.first().is_some_and(|year| (2000..2100).contains(year))
}

/// The newest first, a real one before a test of the same version.
pub fn sorted(all: Vec<Release>, tests: bool) -> Vec<Release> {
    let numbered = all.iter().any(|r| !is_date(&numbers(&r.tag)) && !numbers(&r.tag).is_empty());
    let mut kept: Vec<Release> = all.into_iter().filter(|r| (tests || !r.prerelease) && !numbers(&r.tag).is_empty() && !(numbered && is_date(&numbers(&r.tag)))).collect();
    for release in &mut kept {
        release.version = numbers(&release.tag).iter().map(u32::to_string).collect::<Vec<_>>().join(".");
    }
    kept.sort_by(|a, b| compare(&b.version, &a.version).then(a.prerelease.cmp(&b.prerelease)));
    kept
}

impl Engine {
    pub async fn agent_releases(&self) -> Result<Vec<Release>> {
        let tests = self.renewal.tests();
        let mut all = sorted(self.cloud.own_releases().await?, tests);
        all.truncate(15);
        Ok(all)
    }

    /// The version that is newer than this one.
    pub async fn look_for_agent(&self) -> Result<Option<String>> {
        let tag = match self.renewal.tests() {
            true => Some(sorted(self.cloud.own_releases().await?, true).into_iter().next().ok_or(CloudError::Missing("the agent"))?.tag),
            false => None,
        };
        let found = self.cloud.own_release(tag.as_deref()).await?;
        let version = found.version.clone();
        let newer = compare(&version, VERSION) == Ordering::Greater;
        *lock(&self.renewal.found) = newer.then_some(found);
        Ok(newer.then_some(version))
    }

    pub async fn install_agent_release(self: &Arc<Self>, tag: &str) -> Result<()> {
        // It becomes a part of an address.
        if tag.is_empty() || !tag.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c)) {
            return Err(CloudError::Unclear.into());
        }
        let found = self.cloud.own_release(Some(tag)).await?;
        *lock(&self.renewal.found) = Some(found);
        self.install_agent()
    }

    /// Goes on after the answer: the window asks how it goes.
    pub fn install_agent(self: &Arc<Self>) -> Result<()> {
        let release = lock(&self.renewal.found).clone().ok_or(RenewError::NothingFound)?;
        let engine = self.clone();
        tokio::spawn(async move { engine.replace_agent(release, true).await });
        Ok(())
    }

    /// `asked` by somebody who can answer the system's questions.
    async fn replace_agent(&self, release: OwnRelease, asked: bool) {
        {
            let mut state = lock(&self.renewal.state);
            if state.active {
                return;
            }
            *state = AgentUpdate { active: true, version: release.version.clone(), ..AgentUpdate::default() };
        }
        tracing::info!(target: "renew", version = release.version, "a new version of the agent");
        let done = self.bring_agent(release, asked).await;
        let mut state = lock(&self.renewal.state);
        state.active = false;
        state.applying = done.is_ok();
        match done {
            Ok(program) => {
                *lock(&self.renewal.ready) = Some(program);
                self.stop();
            }
            Err(error) => {
                tracing::warn!(target: "renew", %error, "the agent stays as it is");
                state.error = error.to_string();
            }
        }
    }

    async fn bring_agent(&self, release: OwnRelease, asked: bool) -> Result<PathBuf> {
        let home = self.renewal.home.program.clone();
        if !home.is_file() {
            return Err(RenewError::NotInstalled);
        }
        if let Some(system) = put::package_manager(&home) {
            lock(&self.renewal.state).applying = true;
            return Ok(tokio::task::spawn_blocking(move || system.upgrade(&release.version, release.tag.as_deref()).map(|()| home)).await.map_err(io::Error::other)??);
        }
        let folder = tempfile::Builder::new().prefix(".agent-update-").tempdir_in(self.config().state_dir)?;
        let archive = download::fetch(&self.cloud, &release.file, folder.path(), |part| {
            let mut state = lock(&self.renewal.state);
            // Parts of a thousand, if the size is known.
            (state.done, state.total) = if part < 0.0 { (0, 0) } else { ((part * 1000.0) as u64, 1000) };
        }).await?;
        lock(&self.renewal.state).applying = true;
        let key = self.cloud.sources.release_key.clone();
        tokio::task::spawn_blocking(move || {
            archive.persist(folder.path().join(put::ARCHIVE)).map_err(|e| e.error)?;
            if let Some(signed) = &release.file.signed {
                fs::write(folder.path().join(put::LIST), &signed.text)?;
                fs::write(folder.path().join(put::SIGNATURE), &signed.signature)?;
            }
            match put::put(folder.path(), &home, &key) {
                Err(RenewError::Place(error)) if asked && error.kind() == io::ErrorKind::PermissionDenied => put::put_as_administrator(folder.path(), &home),
                done => done,
            }
        }).await.map_err(io::Error::other)?
    }

    /// What to start when this engine has ended, if it was replaced.
    pub fn successor(&self) -> Option<PathBuf> {
        lock(&self.renewal.ready).clone()
    }

    pub(crate) async fn look_after_agent(&self) {
        let home = self.renewal.home.program.clone();
        if home.as_os_str().is_empty() {
            return std::future::pending().await;
        }
        tokio::task::spawn_blocking(move || put::tidy(&home));
        let mut pause = FIRST;
        loop {
            tokio::time::sleep(pause).await;
            pause = EVERY;
            match self.look_for_agent().await {
                Ok(Some(_)) if self.streamer.in_session() || !self.guests_here().is_empty() => pause = LATER,
                Ok(Some(version)) => {
                    let release = lock(&self.renewal.found).clone();
                    if let Some(release) = release.filter(|_| self.renewal.may_try(&version, Utc::now().timestamp())) {
                        self.replace_agent(release, false).await;
                    }
                }
                Ok(None) => {}
                Err(error) => tracing::debug!(target: "renew", %error, "nobody knows if there is a newer agent"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool) -> Release {
        Release { tag: tag.into(), prerelease, ..Release::default() }
    }

    #[test]
    fn versions_are_in_order() {
        assert_eq!(numbers("test-3.2.109-abc1234"), [3, 2, 109]);
        assert_eq!(numbers("nightly"), Vec::<u32>::new());
        assert_eq!(compare("3.10", "3.9.9"), Ordering::Greater);
        assert_eq!(compare("v4.0.0", "4.0"), Ordering::Equal);
        assert_eq!(compare(VERSION, "3.2.109"), Ordering::Greater);
    }

    #[test]
    fn the_newest_release_is_first() {
        let all = || vec![release("release-2026.05.01", false), release("v3.2.9", false), release("test-3.2.10", true), release("v3.2.10", false), release("latest", false)];
        let tags = |tests| sorted(all(), tests).into_iter().map(|r| r.tag).collect::<Vec<_>>();
        assert_eq!(tags(true), ["v3.2.10", "test-3.2.10", "v3.2.9"]);
        assert_eq!(tags(false), ["v3.2.10", "v3.2.9"]);
        // Long ago there were only dates.
        assert_eq!(sorted(vec![release("release-2026.05.01", false)], false).len(), 1);
    }

    #[test]
    fn what_failed_is_not_tried_at_once() {
        let folder = tempfile::tempdir().unwrap();
        let renewal = Renewal::new(Home { program: PathBuf::new(), notes: folder.path().join("USBridge") });
        assert!(renewal.may_try("4.1.0", 1000));
        assert!(!renewal.may_try("4.1.0", 1000 + AGAIN - 1));
        assert!(renewal.may_try("4.1.1", 1000));
        assert!(renewal.may_try("4.1.1", 1000 + AGAIN));
        assert!(!renewal.tests());
        renewal.set_tests(true).unwrap();
        assert!(renewal.tests());
        renewal.set_tests(false).unwrap();
        renewal.set_tests(false).unwrap();
        assert!(!renewal.tests());
    }

    /// macOS checks who signed the app itself, which no test can do.
    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn the_new_one_takes_the_place_of_the_old_one() {
        use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
        use axum::{Router, extract::Path as Part, routing::get};
        use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
        use serde_json::json;
        use sha2::{Digest, Sha256};

        use crate::{cloud::{OwnList, Sources}, engine::Desk, streamer::kind::Places};

        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("agent.exe");
        fs::write(&program, "old").unwrap();
        let archive = if cfg!(windows) {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            for name in ["agent.exe", "more.dll"] {
                zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                io::Write::write_all(&mut zip, b"\x7fELF new").unwrap();
            }
            zip.finish().unwrap().into_inner()
        } else {
            b"\x7fELF new".to_vec()
        };
        let key = Ed25519KeyPair::generate().unwrap();
        let list = json!({ "app": "agent", "version": "9.1.0", "platforms": { OwnList::platform(): { "asset": "agent.zip", "sha256": hex::encode(Sha256::digest(&archive)) } } }).to_string();
        let signature = B64.encode(key.sign(list.as_bytes()));
        let news = r#"{"app":"agent","cards":[{"version":"9.1.0","items":[]}]}"#;
        let news_signature = B64.encode(key.sign(news.as_bytes()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let file = async move |Part((tag, name)): Part<(String, String)>| {
            assert_eq!(tag, "v9.1.0");
            match name.as_str() {
                "manifest-agent.json" => list.clone().into_bytes(),
                "manifest-agent.json.sig" => signature.clone().into_bytes(),
                "whatsnew-agent.json" => news.as_bytes().to_vec(),
                "whatsnew-agent.json.sig" => news_signature.clone().into_bytes(),
                _ => archive.clone(),
            }
        };
        let feed = async || r#"<link href="https://github.com/x/releases/tag/v9.1.0"/> <link href="https://github.com/x/releases/tag/test-9.0.0-ab"/>"#;
        let router = Router::new().route("/releases/download/{tag}/{name}", get(file)).route("/releases.atom", get(feed));
        tokio::spawn(async move { axum::serve(listener, router).await });

        let settings = folder.path().join("config.yml");
        fs::write(&settings, format!("state_dir: '{}'\n", folder.path().join("state").display())).unwrap();
        let sources = Sources { backend: "http://127.0.0.1:1".into(), own_releases: format!("{base}/releases/"), own_list: format!("{base}/limited"), release_key: B64.encode(key.public_key()), ..Sources::none() };
        let home = Home { program: program.clone(), notes: folder.path().join("notes") };
        let engine = Engine::open_with(&settings, Places::new, sources, Desk { home, ..Desk::none() }).unwrap();
        assert!(matches!(engine.install_agent(), Err(RenewError::NothingFound)));
        engine.renewal.set_tests(true).unwrap();
        assert_eq!(engine.look_for_agent().await.unwrap().as_deref(), Some("9.1.0"));
        assert_eq!(engine.news().await[0].version, "9.1.0");
        engine.install_agent().unwrap();
        tokio::time::timeout(Duration::from_secs(20), async {
            while engine.successor().is_none() {
                assert_eq!(engine.renewal.state().error, "");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.unwrap();
        assert_eq!((engine.successor(), fs::read(&program).unwrap()), (Some(program), b"\x7fELF new".to_vec()));
        assert!(engine.install_agent_release("../../x").await.is_err());
    }
}
