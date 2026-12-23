//! The virtual monitor is there only while somebody looks at it. Left behind,
//! it would be a screen new windows open on and nobody sees.

use std::{fs, io, path::PathBuf, time::{Duration, Instant}};

use serde_json::{Map, Value};
use usbridge_agent_host::screens::{ScreenError, Screens, made::{Changes, Shape}};

use crate::{Engine, display::{Device, Mode}, engine::{EngineError, lock}, files, streamer::{kind::{Family, Kind}, outputs::{VIRTUAL, Virtual}}};

type Result<T, E = EngineError> = std::result::Result<T, E>;

const TICK: Duration = Duration::from_secs(2);
/// A client that lost its network, or whose streamer starts anew, is back
/// sooner.
const GRACE: Duration = Duration::from_secs(3);
/// A streamer may need long to say that somebody is there.
const STARTUP: Duration = Duration::from_secs(30);
/// The system may have switched the others on again.
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// A client does not wait longer.
const PATIENCE: Duration = Duration::from_secs(10);

/// Sizes to stream it in, besides its own.
const SIZES: [(u32, u32); 9] = [(3840, 2160), (3440, 1440), (2560, 1600), (2560, 1440), (1920, 1200), (1920, 1080), (1600, 900), (1280, 800), (1280, 720)];
const RATES: [u32; 7] = [30, 60, 90, 120, 144, 165, 240];

/// What a client sees of it in the list of monitors.
pub fn device(shape: Shape) -> Device {
    let fps: Vec<u32> = RATES.into_iter().filter(|r| *r < shape.hz).chain((shape.hz <= 240).then_some(shape.hz)).collect();
    let own = (shape.width, shape.height);
    let smaller = SIZES.into_iter().filter(|size| size.0 <= own.0 && size.1 <= own.1 && *size != own);
    let path = format!("{VIRTUAL}{shape}");
    Device { name: format!("Virtual Display ({shape})"), pin: Some(path.clone()), path, bus: "virtual", connected: true, supported_modes: std::iter::once(own).chain(smaller).map(|size| Mode::new(size, &fps)).collect(), ..Device::default() }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Up(Shape),
    Down,
    /// The others off again.
    Alone,
}

/// Who is looking, as far as it is known.
#[derive(Debug, Default)]
pub struct Session {
    up: Option<Shape>,
    since: Option<Instant>,
    idle: Option<Instant>,
    looked: Option<Instant>,
    /// The client said that it goes. The streamer notices a little later.
    left: bool,
}

impl Session {
    /// What to do now. `wanted` is the virtual monitor to stream, if any.
    fn next(&mut self, now: Instant, wanted: Option<Shape>, active: bool, alone: bool) -> Option<Step> {
        let over = |since: Option<Instant>, time| since.is_none_or(|s| now.duration_since(s) >= time);
        self.left &= active;
        let Some(wanted) = wanted else { return self.up.map(|_| Step::Down) };
        if self.left {
            return None;
        }
        if active {
            self.idle = None;
            if self.up != Some(wanted) {
                // An older client, which does not say that it comes.
                return Some(Step::Up(wanted));
            }
            return (alone && over(self.looked, LOOK_AGAIN)).then_some(Step::Alone);
        }
        if self.up.is_none() || !over(self.since, STARTUP) {
            self.idle = None;
            return None;
        }
        let idle = *self.idle.get_or_insert(now);
        over(Some(idle), GRACE).then_some(Step::Down)
    }
}

/// Punktfunk on Windows switches the monitor of the same driver itself.
fn has_its_own(kind: Kind) -> bool {
    cfg!(windows) && kind == Kind::Punktfunk
}

impl Engine {
    pub async fn can_make_monitors(&self) -> bool {
        match self.streamer.kind().family() {
            Family::Punktfunk => true,
            Family::Sunshine if cfg!(target_os = "macos") => false,
            _ => self.display.ask(|screens| screens.can_make()).await,
        }
    }

    fn changes_file(&self) -> PathBuf {
        self.config().state_dir.join("virtual_session_state.json")
    }

    fn changes(&self) -> Option<Changes> {
        serde_json::from_slice(&fs::read(self.changes_file()).ok()?).ok()
    }

    fn note(&self, changes: Option<&Changes>) -> io::Result<()> {
        match changes {
            Some(changes) => files::replace(&self.changes_file(), &serde_json::to_vec(changes)?),
            None => match fs::remove_file(self.changes_file()) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    /// In the list of monitors, if there is one to pick.
    pub async fn virtual_monitor(&self) -> Option<Device> {
        let picked = self.wanted();
        let shape = picked.or(*lock(&self.display.offered))?;
        if !self.can_make_monitors().await {
            return None;
        }
        let up = self.is_virtual_up();
        let device = device(shape);
        Some(Device { primary: Some(up && self.virtual_is_primary()), monitor_id: device.path.clone(), enabled: Some(up && picked.is_some()), ..device })
    }

    /// The streamer goes back to a real monitor if it captured this one.
    pub async fn remove_virtual(&self, path: &str) -> Result<()> {
        lock(&self.display.offered).take_if(|shape| path == format!("{VIRTUAL}{shape}"));
        if self.streamer.pin() == path && path.starts_with(VIRTUAL) { self.stream_real().await } else { Ok(()) }
    }

    /// The virtual monitor clients are to see, if it is one.
    fn wanted(&self) -> Option<Shape> {
        self.streamer.pin().strip_prefix(VIRTUAL)?.parse().ok()
    }

    pub fn is_virtual_up(&self) -> bool {
        has_its_own(self.streamer.kind()) || self.changes().is_some()
    }

    pub fn virtual_is_primary(&self) -> bool {
        match self.streamer.kind().family() {
            Family::Usbridge => !matches!(self.streamer.setting("virtual_display_primary").to_lowercase().as_str(), "false" | "0" | "no" | "off"),
            Family::Sunshine => Virtual::load(&self.streamer.places).primary.unwrap_or(true),
            Family::Punktfunk => cfg!(windows),
        }
    }

    /// Tells if one that is there has changed.
    pub async fn set_virtual_primary(&self, primary: bool) -> Result<bool> {
        match self.streamer.kind().family() {
            Family::Usbridge => drop(self.streamer.set(&[("virtual_display_primary", &primary.to_string())])?),
            Family::Sunshine => Virtual { primary: Some(primary), ..Virtual::load(&self.streamer.places) }.save(&self.streamer.places)?,
            Family::Punktfunk => return Ok(false),
        }
        let _session = self.session.lock().await;
        let Some(changes) = self.changes().filter(|c| c.mode.hz > 0) else { return Ok(false) };
        self.with_changes(changes, move |screens, changes| screens.set_made_primary(primary, changes)).await.map(|()| true)
    }

    pub fn set_virtual_alone(&self, alone: bool) -> Result<()> {
        if self.config().virtual_display_exclusive != alone {
            self.change(|c| c.virtual_display_exclusive = alone)?;
        }
        if has_its_own(self.streamer.kind()) {
            let path = self.streamer.places.data(Family::Punktfunk).join("display-settings.json");
            let mut policy: Map<String, Value> = fs::read(&path).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
            policy.insert("topology".into(), if alone { "exclusive" } else { "primary" }.into());
            policy.entry("version").or_insert(1.into());
            files::replace(&path, &serde_json::to_vec_pretty(&policy).expect("plain data"))?;
        }
        Ok(())
    }

    /// Whatever happens, what was done is written down.
    async fn with_changes(&self, mut changes: Changes, work: impl FnOnce(&dyn Screens, &mut Changes) -> Result<(), ScreenError> + Send + 'static) -> Result<()> {
        let (changes, done) = self.display.ask(move |screens| {
            let done = work(screens, &mut changes);
            (changes, done)
        }).await;
        let nothing = changes == Changes::default();
        self.note((!nothing).then_some(&changes))?;
        Ok(done?)
    }

    async fn step(&self, session: &mut Session, step: Step) -> Result<()> {
        let now = Instant::now();
        match step {
            Step::Down => {
                *session = Session { left: session.left, ..Session::default() };
                self.undo().await
            }
            Step::Alone => {
                session.looked = Some(now);
                self.with_changes(self.changes().unwrap_or_default(), |screens, changes| screens.leave_alone(changes)).await
            }
            Step::Up(shape) => {
                self.undo().await?;
                *session = Session { up: Some(shape), since: Some(now), looked: Some(now), ..Session::default() };
                let alone = self.config().virtual_display_exclusive;
                if has_its_own(self.streamer.kind()) {
                    // It is not there yet: later the others are switched off.
                    session.looked = None;
                    return Ok(());
                }
                let primary = self.virtual_is_primary();
                tracing::info!(target: "display", %shape, primary, alone, "the virtual monitor comes");
                self.with_changes(Changes::default(), move |screens, changes| screens.attach(shape, primary, alone, changes)).await
            }
        }
    }

    /// All monitors as they were.
    async fn undo(&self) -> Result<()> {
        let Some(mut changes) = self.changes() else { return Ok(()) };
        tracing::info!(target: "display", "the monitors come back");
        self.display.ask(move |screens| {
            // Without a size it was the streamer's own.
            if changes.mode.hz == 0 { screens.bring_back(&mut changes) } else { screens.undo(changes) }
        }).await?;
        Ok(self.note(None)?)
    }

    /// A client is about to start its stream: the monitor has to be there for
    /// the first picture.
    pub async fn session_starts(&self) {
        let Ok(mut session) = tokio::time::timeout(PATIENCE, self.session.lock()).await else { return };
        session.left = false;
        if let Some(shape) = self.wanted().filter(|w| session.up != Some(*w)) {
            self.try_step(&mut session, Step::Up(shape)).await;
        }
        self.find_streamed().await;
    }

    pub async fn session_ends(&self) {
        let mut session = self.session.lock().await;
        session.left = true;
        self.try_step(&mut session, Step::Down).await;
    }

    async fn try_step(&self, session: &mut Session, step: Step) {
        if let Err(error) = self.step(session, step).await {
            tracing::warn!(target: "display", ?step, %error, "the virtual monitor gives trouble");
        }
    }

    pub(crate) async fn look_after_virtual_monitor(&self) {
        // An engine before this one may have left it.
        if let Err(error) = self.undo().await {
            tracing::warn!(target: "display", %error, "a virtual monitor was left behind");
        }
        let mut tick = tokio::time::interval(TICK);
        loop {
            tick.tick().await;
            let mut session = self.session.lock().await;
            let step = session.next(Instant::now(), self.wanted(), self.streamer.in_session(), self.config().virtual_display_exclusive);
            if let Some(step) = step {
                self.try_step(&mut session, step).await;
            }
        }
    }

    /// For the end of the engine.
    pub(crate) async fn leave_no_virtual_monitor(&self) {
        let mut session = self.session.lock().await;
        self.try_step(&mut session, Step::Down).await;
    }
}

#[cfg(test)]
mod tests {
    use usbridge_agent_host::screens::Stage;

    use super::*;
    use crate::engine::{Desk, tests::engine_with};

    fn shape() -> Shape {
        "2560x1440@120".parse().unwrap()
    }

    #[test]
    fn it_is_streamed_in_what_it_can_show() {
        let shown = device(shape());
        assert_eq!((shown.path.as_str(), shown.supported_modes[0].width), ("virtual:2560x1440@120", 2560));
        assert_eq!(shown.supported_modes[0].fps, [30, 60, 90, 120]);
        assert!(shown.supported_modes.iter().all(|m| m.width <= 2560 && m.height <= 1440) && shown.supported_modes.len() == 6);
    }

    #[test]
    fn it_comes_and_goes_with_the_client() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut session = Session::default();
        assert_eq!(session.next(at(0), Some(shape()), false, false), None);
        assert_eq!(session.next(at(0), Some(shape()), true, false), Some(Step::Up(shape())));
        (session.up, session.since, session.looked) = (Some(shape()), Some(at(0)), Some(at(0)));
        assert_eq!(session.next(at(2), Some(shape()), true, true), None);
        assert_eq!(session.next(at(11), Some(shape()), true, true), Some(Step::Alone));
        assert_eq!(session.next(at(20), Some(shape()), false, false), None, "still starting");
        assert_eq!(session.next(at(40), Some(shape()), false, false), None);
        assert_eq!(session.next(at(42), Some(shape()), true, false), None, "it was only a short break");
        assert_eq!(session.next(at(44), Some(shape()), false, false), None);
        assert_eq!(session.next(at(48), Some(shape()), false, false), Some(Step::Down));
        assert_eq!(session.next(at(48), None, true, false), Some(Step::Down), "a real monitor is streamed");
        // Who said good-bye does not count, however long the streamer thinks so.
        session = Session { left: true, ..Session::default() };
        assert_eq!(session.next(at(50), Some(shape()), true, false), None);
        assert_eq!(session.next(at(52), Some(shape()), false, false), None);
        assert_eq!(session.next(at(54), Some(shape()), true, false), Some(Step::Up(shape())));
    }

    #[tokio::test]
    async fn everything_is_as_before_when_it_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let stage = Stage::with(&["DELL", "LG", "VDD"]);
        {
            let mut all = stage.0.lock().unwrap();
            (all[2].ours, all[2].on, all[2].size) = (true, false, (0, 0));
        }
        let engine = engine_with(folder.path(), Desk { screens: Box::new(stage.clone()), ..Desk::none() });
        // Its real settings are beside this program.
        *lock(&engine.streamer.kind) = Kind::Rubylight;
        let state = || stage.0.lock().unwrap().iter().map(|m| (m.on, m.primary)).collect::<Vec<_>>();
        let before = state();
        engine.set_virtual_alone(true).unwrap();
        engine.session_starts().await;
        assert_eq!(state(), before, "a real monitor is streamed");

        engine.stream("virtual:1920x1080@60").await.unwrap();
        engine.session_starts().await;
        assert_eq!(state(), [(false, false), (false, false), (true, true)]);
        assert!(engine.is_virtual_up());
        engine.session_ends().await;
        assert_eq!(state(), before);
        assert!(!engine.is_virtual_up());

        engine.set_virtual_alone(false).unwrap();
        engine.set_virtual_primary(false).await.unwrap();
        engine.session_starts().await;
        assert_eq!(state(), [(true, true), (true, false), (true, false)]);
        assert!(engine.set_virtual_primary(true).await.unwrap());
        assert_eq!(state()[2], (true, true));

        // The engine is gone before it could tidy up.
        drop(engine);
        let engine = crate::engine::tests::engine_with(folder.path(), Desk { screens: Box::new(stage.clone()), ..Desk::none() });
        engine.undo().await.unwrap();
        assert_eq!(state(), before);
    }
}
