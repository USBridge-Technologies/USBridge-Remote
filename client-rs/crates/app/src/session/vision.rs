//! Finds things in the video, on this computer: for assistants that ask what
//! is on the screen, and drawn over the picture for whoever wants to see it.

use std::{sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

use tokio::{sync::watch, task::{AbortHandle, spawn_blocking}, time::{sleep, timeout}};
use usbridge_core::{api::AgentClient, mcp};
use usbridge_stream::{Sample, next_frame};
use usbridge_vision::{Error, Files, Finder, Icon, Picture, Screen, Text, Watch, download, missing, number, overlay};

use crate::{app::{App, lock}, session::media::Media};

/// A still screen sends no frames.
const FRAME: Duration = Duration::from_secs(2);
/// The marks keep their own pace, 5 to 10 a second at most, whatever the
/// stream's: a pause between looks, after the look itself.
const ICONS_EVERY: Duration = Duration::from_millis(100);
const TEXT_EVERY: Duration = Duration::from_millis(2000);
/// Where the system reads it. A look that took long is followed by a longer
/// pause: reading may take a third of the time at most, and the computer is
/// there for the stream.
const QUICK_TEXT_EVERY: Duration = Duration::from_millis(500);
const REST: u32 = 2;
/// An assistant waits this long for the models, and then hears that it should
/// ask again.
const PATIENCE: Duration = Duration::from_secs(20);
const MB: u64 = 1_000_000;

#[derive(Clone, Default)]
enum State {
    #[default]
    Off,
    /// Of what has to come, in percent.
    Downloading(u64),
    Loading,
    Ready(Arc<Finder>),
    Failed(String),
}

#[derive(Default)]
struct Work {
    /// Counts starts and stops: what an earlier one still reports is old.
    turn: u64,
    state: State,
}

#[derive(Default)]
pub struct Vision {
    work: watch::Sender<Work>,
    loading: Mutex<Option<AbortHandle>>,
    /// The two that draw, while they do.
    drawing: Mutex<Option<[AbortHandle; 2]>>,
    marks: Mutex<Marks>,
}

#[derive(Default)]
struct Marks {
    icons: Vec<Icon>,
    text: Vec<Text>,
}

impl Vision {
    pub fn draws(&self) -> bool {
        lock(&self.drawing).is_some()
    }

    /// What there is to say of the models, and whether they failed.
    pub fn note(&self) -> (String, bool) {
        match &self.work.borrow().state {
            State::Off => match Files::find().map(|f| missing(&f)) {
                Ok(0) => (String::new(), false),
                Ok(size) => (format!("Downloads {} MB once.", size.div_ceil(MB)), false),
                Err(error) => (error.to_string(), false),
            },
            State::Downloading(percent) => (format!("Downloading… {percent}%"), false),
            State::Loading => ("Loading…".into(), false),
            State::Ready(_) => (String::new(), false),
            State::Failed(why) => (why.clone(), true),
        }
    }

    fn set(&self, turn: u64, state: State) {
        self.work.send_if_modified(|work| {
            let current = work.turn == turn;
            if current {
                work.state = state;
            }
            current
        });
    }

    /// Once they are loaded, or why they will not be.
    async fn finder(&self) -> Result<Arc<Finder>, String> {
        let mut work = self.work.subscribe();
        let work = work.wait_for(|w| !matches!(w.state, State::Downloading(_) | State::Loading)).await.map_err(|e| e.to_string())?;
        match &work.state {
            State::Ready(finder) => Ok(finder.clone()),
            State::Failed(why) => Err(why.clone()),
            _ => Err("The local models are switched off.".into()),
        }
    }
}

/// Loads the models if something needs them now, and lets go of them if
/// nothing does. `changed` hears of every step, on any thread.
pub fn refresh(app: &Arc<App>, changed: fn(&Arc<App>)) {
    let vision = &app.vision;
    let wanted = vision.draws() || app.settings().local_models && lock(&app.mcp).is_some();
    begin(app, wanted, changed);
}

/// The same, for a switch that was just turned on: what is missing comes now
/// and not when it is first needed.
pub fn prepare(app: &Arc<App>, changed: fn(&Arc<App>)) {
    begin(app, true, changed);
}

fn begin(app: &Arc<App>, wanted: bool, changed: fn(&Arc<App>)) {
    let vision = &app.vision;
    let mut turn = None;
    vision.work.send_if_modified(|work| {
        let idle = matches!(work.state, State::Off | State::Failed(_));
        let change = if wanted { idle } else { !matches!(work.state, State::Off) };
        if change {
            work.turn += 1;
            work.state = if wanted { State::Loading } else { State::Off };
            turn = Some(work.turn);
        }
        change
    });
    let Some(turn) = turn else { return };
    if let Some(old) = lock(&vision.loading).take() {
        old.abort();
    }
    if wanted {
        let task = app.runtime.spawn(load(app.clone(), turn, changed));
        *lock(&vision.loading) = Some(task.abort_handle());
    }
    changed(app);
}

async fn load(app: Arc<App>, turn: u64, changed: fn(&Arc<App>)) {
    let step = |state| {
        app.vision.set(turn, state);
        changed(&app);
    };
    let work = async {
        let files = Files::find()?;
        let size = missing(&files);
        if size > 0 {
            let last = Mutex::new(None);
            download(&files, |came| {
                let percent = came * 100 / size;
                if lock(&last).replace(percent) != Some(percent) {
                    step(State::Downloading(percent));
                }
            })
            .await?;
            step(State::Loading);
        }
        spawn_blocking(move || Finder::load(&files)).await.unwrap_or_else(|e| Err(Error::Runtime(e.to_string())))
    };
    match work.await {
        Ok(finder) => step(State::Ready(Arc::new(finder))),
        Err(error) => {
            tracing::warn!(target: "vision", %error, "no local models");
            step(State::Failed(error.to_string()));
        }
    }
}

/// Draws what is found over the video, or no longer.
pub fn draw(app: &Arc<App>, on: bool) {
    let mut drawing = lock(&app.vision.drawing);
    if on == drawing.is_some() {
        return;
    }
    if on {
        let spawn = |text| app.runtime.spawn(look(app.me(), text)).abort_handle();
        *drawing = Some([spawn(false), spawn(true)]);
    } else {
        drawing.take().into_iter().flatten().for_each(|task| task.abort());
        // Whoever draws holds the marks and then asks whether it still should.
        drop(drawing);
        let mut marks = lock(&app.vision.marks);
        *marks = Marks::default();
        if let Some(media) = app.remote.media() {
            media.set_marks(None);
        }
    }
}

/// What the last look saw, of what stream.
#[derive(Default)]
struct Seen {
    media: Option<Weak<Media>>,
    icons: Watch<Icon>,
    text: Watch<Text>,
}

/// Icons are found many times faster than text is read, so each has its own
/// pace.
async fn look(app: Weak<App>, text: bool) {
    let mut seen = Seen::default();
    loop {
        let mut pause = if text { TEXT_EVERY } else { ICONS_EVERY };
        {
            let Some(app) = app.upgrade() else { return };
            if let Some(media) = app.remote.media() && let Ok(finder) = app.vision.finder().await {
                // The marks went with the stream they were drawn on.
                if !seen.media.as_ref().is_some_and(|last| last.ptr_eq(&Arc::downgrade(&media))) {
                    seen = Seen { media: Some(Arc::downgrade(&media)), ..Seen::default() };
                }
                let quick = text && finder.reads_quickly();
                let mut last = std::mem::take(&mut seen);
                let looked = spawn_blocking(move || {
                    let result = look_once(&app, &finder, text, &mut last);
                    (last, result)
                })
                .await;
                if let Ok((last, result)) = looked {
                    seen = last;
                    match result {
                        Ok(took) if quick => pause = QUICK_TEXT_EVERY.max(took * REST),
                        Ok(_) => (),
                        Err(error) => tracing::warn!(target: "vision", %error, "could not look at the video"),
                    }
                }
            }
        }
        sleep(pause).await;
    }
}

/// How long it took, without the wait for a frame.
fn look_once(app: &Arc<App>, finder: &Finder, text: bool, seen: &mut Seen) -> Result<Duration, Error> {
    // What is drawn stays on a still screen.
    let Some(frame) = next_frame(FRAME) else { return Ok(Duration::ZERO) };
    let start = Instant::now();
    let picture = picture_of(&frame);
    let publish = |change: &dyn Fn(&mut Marks)| {
        let mut marks = lock(&app.vision.marks);
        // It may have been switched off meanwhile.
        if let (true, Some(media)) = (app.vision.draws(), app.remote.media()) {
            change(&mut marks);
            let marks = &mut *marks;
            number(&mut marks.icons, &mut marks.text);
            let (width, height) = (frame.width as u32, frame.height as u32);
            media.set_marks(Some((&overlay(&marks.icons, &marks.text, width, height), width, height)));
        }
    };
    if text {
        if let Some(found) = seen.text.text(finder, &picture, |placed| publish(&|m| m.text.clone_from(&placed)))? {
            publish(&|m| m.text.clone_from(&found));
        }
    } else if let Some(found) = seen.icons.icons(finder, &picture)? {
        publish(&|m| m.icons.clone_from(&found));
    }
    Ok(start.elapsed())
}

fn picture_of(frame: &Sample) -> Picture {
    Picture::from_rgba(&frame.pixels, frame.width, frame.height)
}

/// What the proxy for assistants works with: the machine a session is with.
pub struct Assisted {
    app: Weak<App>,
    /// Whether the desktop is less than the last picture.
    has_bars: AtomicBool,
}

impl Assisted {
    pub fn new(app: Weak<App>) -> Self {
        Self { app, has_bars: AtomicBool::new(false) }
    }
}

impl mcp::Session for Assisted {
    fn agent(&self) -> Option<AgentClient> {
        self.app.upgrade()?.remote.target()?.agent.clone()
    }

    fn picture(&self) -> Option<Picture> {
        let app = self.app.upgrade()?;
        app.remote.media()?;
        let target = app.remote.target()?;
        let picture = picture_of(&*next_frame(FRAME)?);
        // The mouse of such a machine is placed on the desktop alone.
        let size = (picture.width, picture.height);
        let picture = if app.runtime.block_on(target.places_on_desktop()) { picture.without_bars() } else { picture };
        self.has_bars.store((picture.width, picture.height) != size, Ordering::Relaxed);
        Some(picture)
    }

    fn mouse(&self, place: (f64, f64), button: Option<(u8, bool)>) -> bool {
        // Where the picture has bars, only the agent knows the desktop in it.
        let media = self.app.upgrade().and_then(|app| app.remote.media()).filter(|_| !self.has_bars.load(Ordering::Relaxed));
        media.inspect(|media| media.assist(place, button)).is_some()
    }

    fn hold(&self, keys: u8, down: bool) -> bool {
        // Left Ctrl, Shift, Alt and Super.
        const KEYS: [u8; 4] = [0xA2, 0xA0, 0xA4, 0x5B];
        let Some(media) = self.app.upgrade().and_then(|app| app.remote.media()) else { return false };
        KEYS.iter().enumerate().filter(|(bit, _)| keys & 1 << bit != 0).for_each(|(_, key)| media.press(*key, down));
        true
    }

    fn finds(&self) -> bool {
        self.app.upgrade().is_some_and(|app| app.settings().local_models)
    }

    fn find(&self, picture: &Picture, text: bool) -> Result<Screen, String> {
        let app = self.app.upgrade().ok_or("The client is closing.")?;
        let finder = app.runtime.block_on(async { timeout(PATIENCE, app.vision.finder()).await });
        let finder = finder.map_err(|_| "The local models are still being prepared. Try again in a minute.")??;
        finder.screen(picture, text).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_an_earlier_start_reports_is_not_heard() {
        let vision = Vision::default();
        assert!(vision.finder().await.is_err());
        vision.work.send_modify(|w| *w = Work { turn: 2, state: State::Loading });
        vision.set(1, State::Failed("old".into()));
        assert_eq!(vision.note(), ("Loading…".into(), false));
        vision.set(2, State::Downloading(34));
        assert_eq!(vision.note(), ("Downloading… 34%".into(), false));
        assert!(timeout(Duration::from_millis(10), vision.finder()).await.is_err(), "it waits");
        vision.set(2, State::Failed("no space".into()));
        assert_eq!((vision.note(), vision.finder().await.err()), (("no space".into(), true), Some("no space".into())));
    }
}
