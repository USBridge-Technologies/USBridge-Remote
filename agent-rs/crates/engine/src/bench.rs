//! What the client's benchmark of streamers needs from this side: the same
//! monitor for all of them, a picture that moves on it, and how busy the
//! computer is meanwhile.

use std::{collections::HashMap, env, process::Stdio, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

use chrono::{DateTime, Utc};
use serde::Serialize;
use tokio::{io::{AsyncBufReadExt, AsyncReadExt, BufReader}, sync::oneshot, task::JoinHandle, time::{sleep, timeout}};
use usbridge_agent_host::{about, load::{Recording, Sample}, screens::{Area, Monitor, ScreenError, made::Shape}};
use usbridge_bench::{Options, Place};

use crate::{Engine, engine::{EngineError, lock}, streamer::{StreamerError, Switched, kind::{Family, Kind}, outputs::VIRTUAL, process::command}, streaming::known};

type Result<T, E = EngineError> = std::result::Result<T, E>;

/// How the client calls the virtual monitor.
pub const MADE: &str = "virtual";
/// Punktfunk makes a monitor of its own on KDE, and calls it so.
const PUNKTFUNKS: &str = "Virtual-punktfunk";
/// If the client goes without a word, the picture does not stay for ever.
const LONGEST: Duration = Duration::from_secs(15 * 60);
/// Until the picture is there.
const COMES: Duration = Duration::from_secs(15);
/// Monitors come and go for a while when a streamer brings its own.
const SETTLED: Duration = Duration::from_secs(3);
const SETTLES: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq)]
enum Target {
    Monitor(String),
    Made(Shape),
}

impl Target {
    fn name(&self) -> String {
        match self {
            Self::Monitor(id) => id.clone(),
            Self::Made(_) => MADE.into(),
        }
    }
}

/// What is on the screen, in the words the client knows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Shown {
    pub player: &'static str,
    pub content: String,
    pub playing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<DateTime<Utc>>,
    /// Where it was to be, and where it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub requested_monitor: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub monitor: String,
}

struct Picture {
    shown: Shown,
    stop: oneshot::Sender<()>,
    ended: JoinHandle<()>,
}

#[derive(Default)]
struct State {
    target: Option<Target>,
    /// What each streamer captured before.
    own: HashMap<Kind, String>,
    /// The streamer has not noticed the change yet: the client is about to
    /// take another one anyway.
    stale: bool,
    picture: Option<Picture>,
    recording: Option<Recording>,
}

#[derive(Default)]
pub struct Bench {
    /// One thing after the other.
    work: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

impl Bench {
    async fn stop_picture(&self) {
        let Some(Picture { stop, ended, .. }) = lock(&self.state).picture.take() else { return };
        drop(stop);
        let _ = ended.await;
    }

    /// It decides which monitor is captured for now.
    pub fn is_aimed(&self) -> bool {
        self.target().is_some()
    }

    fn target(&self) -> Option<Target> {
        lock(&self.state).target.clone()
    }
}

#[derive(Debug, Serialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub active_backend: &'static str,
    pub available_backends: Vec<&'static str>,
    /// Those there are for this system, installed or not.
    pub listed_backends: &'static [&'static str],
    pub video: Shown,
    pub monitors: Vec<Choice>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub monitor: String,
    pub gpu: &'static str,
}

const LISTED: &[&str] = match () {
    () if cfg!(windows) => &["sunshine", "rustshine", "punktfunk", "vibepollo", "rubylight"],
    () if cfg!(target_os = "linux") => &["sunshine", "rustshine", "punktfunk", "vibepollo"],
    () => &["sunshine", "rustshine"],
};

/// The one most of the picture is on.
fn monitor_under(monitors: &[Monitor], place: Place) -> Option<&Monitor> {
    let (x, y) = (place.x + (place.width / 2) as i32, place.y + (place.height / 2) as i32);
    monitors.iter().filter(|m| m.on).find(|m| (m.area.x..m.area.x + m.area.width).contains(&x) && (m.area.y..m.area.y + m.area.height).contains(&y))
}

fn place(Area { x, y, width, height }: Area) -> Option<Place> {
    (width > 0 && height > 0).then(|| Place { x, y, width: width.unsigned_abs(), height: height.unsigned_abs() })
}

/// Starts this program once more, for the picture, and waits until it is there.
async fn open(options: &Options) -> Result<(Place, oneshot::Sender<()>, JoinHandle<()>)> {
    let failed = |why: &str| EngineError::Picture(why.trim().to_owned());
    let mut child = command(&env::current_exe()?).args(options.arguments()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let (out, err) = (child.stdout.take().expect("asked for"), child.stderr.take().expect("asked for"));
    // Both are read to their end, or it would have to wait with what it says.
    let why = tokio::spawn(async move {
        let mut text = String::new();
        let _ = BufReader::new(err).read_to_string(&mut text).await;
        text
    });
    let mut out = BufReader::new(out).lines();
    let line = match timeout(COMES, out.next_line()).await {
        Ok(Ok(Some(line))) => line,
        Ok(_) => return Err(failed(&why.await.unwrap_or_default())),
        Err(_) => return Err(failed("it takes too long")),
    };
    let place = line.parse().map_err(|_| failed(&line))?;
    let (stop, stopped) = oneshot::channel::<()>();
    let ended = tokio::spawn(async move {
        tokio::select! {
            status = child.wait() => {
                let why = why.await.unwrap_or_default();
                return tracing::warn!(target: "bench", ?status, why, "the picture is gone");
            }
            _ = stopped => {}
            () = sleep(LONGEST) => tracing::warn!(target: "bench", "nobody stops the picture"),
        }
        let _ = child.kill().await;
    });
    Ok((place, stop, ended))
}

impl Engine {
    async fn screens_now(&self) -> Vec<Monitor> {
        self.display.ask(|screens| screens.list().unwrap_or_default()).await
    }

    /// What the virtual monitor is, or would be.
    fn bench_shape(&self) -> Shape {
        let streamed = || self.streamer.pin().strip_prefix(VIRTUAL)?.parse().ok();
        match self.bench.target() {
            Some(Target::Made(shape)) => shape,
            _ => streamed().or(*lock(&self.display.offered)).unwrap_or(Shape { width: 1920, height: 1080, hz: 120 }),
        }
    }

    pub async fn bench_status(&self) -> Status {
        static CARDS: OnceLock<String> = OnceLock::new();
        let cards = tokio::task::spawn_blocking(|| CARDS.get_or_init(|| about::graphics().join(" + ")).as_str());
        let (monitors, can_make, cards) = tokio::join!(self.screens_now(), self.can_make_monitors(), cards);
        let mut monitors: Vec<Choice> = monitors.into_iter().filter(|m| m.on && !m.ours).map(|m| {
            let Area { x, y, width, height } = m.area;
            Choice { name: m.title(), id: m.id, x, y, width, height, primary: m.primary }
        }).collect();
        if can_make {
            let shape = self.bench_shape();
            monitors.push(Choice { id: MADE.into(), name: "Virtual display".into(), x: 0, y: 0, width: shape.width as i32, height: shape.height as i32, primary: false });
        }
        let state = lock(&self.bench.state);
        let video = state.picture.as_ref().map(|p| Shown { playing: !p.ended.is_finished(), ..p.shown.clone() });
        Status {
            active_backend: self.streamer.kind().id(),
            available_backends: Kind::ALL.into_iter().filter(|k| self.streamer.places.program(*k).is_some()).map(Kind::id).collect(),
            listed_backends: LISTED,
            video: video.unwrap_or(Shown { player: "built-in", ..Shown::default() }),
            monitors,
            monitor: state.target.as_ref().map(Target::name).unwrap_or_default(),
            gpu: cards.unwrap_or_default(),
        }
    }

    async fn bench_target(&self, monitor: &str) -> Result<Option<Target>> {
        let made = match monitor.trim() {
            "" => return Ok(None),
            MADE => Some(self.bench_shape()),
            other => match other.strip_prefix(VIRTUAL) {
                Some(shape) => Some(shape.parse().map_err(|_| EngineError::Invalid("this is no size of a monitor"))?),
                None => match self.screens_now().await.into_iter().find(|m| m.on && m.id == other) {
                    Some(monitor) if monitor.ours => Some(self.bench_shape()),
                    Some(monitor) => return Ok(Some(Target::Monitor(monitor.id))),
                    None => return Err(ScreenError::NotFound.into()),
                },
            },
        };
        if self.can_make_monitors().await { Ok(made.map(Target::Made)) } else { Err(ScreenError::Unsupported.into()) }
    }

    /// Has all streamers capture that monitor, or what they did before. With
    /// `later` the running one notices only when the client takes one.
    pub async fn bench_monitor(&self, monitor: &str, later: bool) -> Result<()> {
        let _work = self.bench.work.lock().await;
        let target = self.bench_target(monitor).await?;
        let old = self.bench.target();
        if target == old {
            return Ok(());
        }
        if old.is_none() {
            // All at once: some share their settings.
            lock(&self.bench.state).own = Kind::ALL.into_iter().map(|k| (k, self.streamer.pin_of(k))).collect();
        }
        tracing::info!(target: "bench", ?target, "the monitor of all streamers");
        let released = target.is_none();
        lock(&self.bench.state).target = target;
        let kind = self.streamer.kind();
        let moved = if released { self.release()? } else { self.aim(kind).await? == Some(true) };
        if moved && self.streamer.running() {
            if later {
                lock(&self.bench.state).stale = true;
            } else {
                self.restart_streamer().await?;
            }
        }
        self.find_streamed().await;
        Ok(())
    }

    /// Tells if the streamer in use has to start anew.
    fn release(&self) -> Result<bool> {
        let own = std::mem::take(&mut lock(&self.bench.state).own);
        let mut moved = false;
        for (kind, pin) in own {
            // Nothing is written for those that never were here.
            if self.streamer.pin_of(kind) != pin {
                moved |= self.streamer.set_pin_of(kind, &pin)? && kind.family() == self.streamer.kind().family();
            }
        }
        Ok(moved)
    }

    /// Tells if that streamer has to start anew. None if it does not know the
    /// monitor: some do only once they have run.
    async fn aim(&self, kind: Kind) -> Result<Option<bool>> {
        let pin = match self.bench.target() {
            None => return Ok(Some(false)),
            Some(Target::Made(shape)) => format!("{VIRTUAL}{shape}"),
            Some(Target::Monitor(id)) => match self.monitors_for(kind, Duration::ZERO).await.into_iter().find(|d| d.monitor_id == id).and_then(|d| d.pin) {
                Some(pin) => pin,
                None => return Ok(None),
            },
        };
        Ok(Some(self.streamer.set_pin_of(kind, &pin)?))
    }

    pub async fn bench_streamer(&self, kind: &str) -> Result<Switched> {
        let kind = known(kind)?;
        let _work = self.bench.work.lock().await;
        // It would give the next one a start ahead of the others.
        self.bench.stop_picture().await;
        let _supply = self.supply.work.lock().await;
        if self.streamer.places.program(kind).is_none() {
            return Err(StreamerError::NotInstalled(kind.title()).into());
        }
        let aimed = self.aim(kind).await?;
        let stale = std::mem::take(&mut lock(&self.bench.state).stale) || aimed == Some(true);
        let mut switched = if stale && self.streamer.kind() == kind && self.streamer.running() {
            self.streamer.restart(&self.config()).await?
        } else {
            self.take_streamer(kind).await?
        };
        if aimed.is_none() {
            match self.aim(kind).await? {
                Some(true) => {
                    let again = self.streamer.restart(&self.config()).await?;
                    switched.start += again.stop + again.start;
                }
                Some(false) => {}
                None => tracing::warn!(target: "bench", kind = kind.id(), "it does not know the monitor, and captures another"),
            }
        }
        self.find_streamed().await;
        Ok(switched)
    }

    /// The virtual monitor, when all monitors have come to rest.
    async fn settled(&self) -> Option<Monitor> {
        let start = Instant::now();
        let (mut last, mut since) = (Vec::new(), start);
        loop {
            let now: Vec<Monitor> = self.screens_now().await.into_iter().filter(|m| m.on).collect();
            if now != last {
                (last, since) = (now, Instant::now());
            }
            let made = last.iter().find(|m| m.ours);
            if (made.is_some() && since.elapsed() >= SETTLED) || start.elapsed() > SETTLES {
                return made.cloned();
            }
            sleep(Duration::from_millis(500)).await;
        }
    }

    /// Puts the picture on the monitor that is streamed. `fps` is what the
    /// client asks streamers for: the picture must not have less.
    pub async fn bench_picture(&self, fps: u32) -> Result<Shown> {
        let _work = self.bench.work.lock().await;
        self.bench.stop_picture().await;
        let kind = self.streamer.kind();
        let target = self.bench.target();
        let wanted = match &target {
            Some(Target::Made(shape)) if fps == 0 => shape.hz,
            _ => fps,
        };
        let mut options = Options { fps: wanted.clamp(usbridge_bench::FPS, 1000), plate: usbridge_bench::plate(kind.id()), ..Options::default() };
        let mut asked = target.as_ref().map(Target::name).unwrap_or_default();
        if cfg!(target_os = "linux") && kind.family() == Family::Punktfunk && self.streamer.pin().starts_with(VIRTUAL) {
            options.output = Some(PUNKTFUNKS.into());
            asked = PUNKTFUNKS.into();
        } else {
            let monitor = match &target {
                Some(Target::Made(_)) => self.settled().await,
                Some(Target::Monitor(id)) => Some(self.screens_now().await.into_iter().find(|m| m.on && m.id == *id).ok_or(ScreenError::NotFound)?),
                None => None,
            };
            if let Some(monitor) = monitor {
                options.place = place(monitor.area);
                options.output = cfg!(target_os = "linux").then(|| monitor.id.clone()).filter(|id| !id.is_empty());
                asked = monitor.id;
            }
        }
        let (there, stop, ended) = open(&options).await?;
        let monitor = if options.output.as_deref() == Some(PUNKTFUNKS) { asked.clone() } else { monitor_under(&self.screens_now().await, there).map(|m| m.id.clone()).unwrap_or_default() };
        tracing::info!(target: "bench", fps = options.fps, asked, monitor, "the picture is there");
        let shown = Shown { player: "built-in", content: format!("a drive at {} fps", options.fps), playing: true, started_at: Some(Utc::now()), requested_monitor: asked, monitor };
        lock(&self.bench.state).picture = Some(Picture { shown: shown.clone(), stop, ended });
        Ok(shown)
    }

    pub async fn bench_picture_stops(&self) {
        let _work = self.bench.work.lock().await;
        self.bench.stop_picture().await;
    }

    pub fn bench_load(&self) {
        // One before it ends by itself when nobody holds it.
        lock(&self.bench.state).recording = Some(Recording::start());
    }

    pub async fn bench_load_stops(&self) -> std::io::Result<Vec<Sample>> {
        let Some(recording) = lock(&self.bench.state).recording.take() else { return Ok(Vec::new()) };
        tokio::task::spawn_blocking(|| recording.stop()).await.unwrap_or_else(|error| Err(std::io::Error::other(error)))
    }

    /// For the end of the engine: everything as the owner had it.
    pub(crate) async fn end_bench(&self) {
        self.bench.stop_picture().await;
        let was_on = lock(&self.bench.state).target.take().is_some();
        if was_on && let Err(error) = self.release() {
            tracing::warn!(target: "bench", %error, "a streamer keeps the monitor of the benchmark");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use usbridge_agent_host::screens::Stage;

    use super::*;
    use crate::engine::{Desk, tests::engine_with};

    #[test]
    fn the_picture_is_where_its_middle_is() {
        let monitors = Stage::with(&["DELL", "LG"]).0.lock().unwrap().clone();
        let on = |x, y| monitor_under(&monitors, Place { x, y, width: 1920, height: 1080 }).map(|m| m.id.as_str());
        assert_eq!((on(0, 0), on(1920, 0), on(1910, 5), on(9000, 0)), (Some("id-DELL"), Some("id-LG"), Some("id-LG"), None));
    }

    #[tokio::test]
    async fn every_streamer_gets_the_monitor_and_its_own_back() {
        let folder = tempfile::tempdir().unwrap();
        let stage = Stage::with(&["DELL", "LG"]);
        stage.0.lock().unwrap().push(Monitor { id: "id-VDD".into(), name: "VDD".into(), ours: true, ..Default::default() });
        let engine: Arc<Engine> = engine_with(folder.path(), Desk { screens: Box::new(stage.clone()), ..Desk::none() });
        engine.streamer.set_pin_of(Kind::Sunshine, "virtual:1280x720@60").unwrap();
        let pins = || Kind::ALL.map(|k| engine.streamer.pin_of(k));
        let before = pins();

        engine.bench_monitor("virtual:2560x1440@120", true).await.unwrap();
        let status = engine.bench_status().await;
        assert_eq!((status.monitor.as_str(), status.monitors.len(), status.monitors[2].width), ("virtual", 3, 2560));
        assert_eq!(engine.aim(Kind::Punktfunk).await.unwrap(), Some(true));
        assert_eq!(engine.aim(Kind::Punktfunk).await.unwrap(), Some(false), "it has it already");
        assert_eq!(engine.aim(Kind::Vibepollo).await.unwrap(), Some(true));
        assert_eq!(engine.streamer.pin_of(Kind::Sunshine), "virtual:2560x1440@120");
        engine.bench_monitor("", true).await.unwrap();
        assert_eq!(pins(), before);

        for wrong in ["id-none", "virtual:big", "id-VDD "] {
            assert!(engine.bench_monitor(wrong, true).await.is_err(), "{wrong}");
        }
        assert_eq!((engine.bench_status().await.monitor.as_str(), engine.bench.target()), ("", None));
        assert!(matches!(engine.bench_streamer("rubylight").await, Err(EngineError::Streamer(StreamerError::NotInstalled(_)))));
        assert!(engine.bench_load_stops().await.unwrap().is_empty());
    }
}
