//! Runs the streamers of a machine one after the other and records each with
//! the same moving picture.

use std::{sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::{Duration, Instant}};

use tokio::{sync::{Notify, mpsc::{UnboundedReceiver, unbounded_channel}}, time::{sleep, timeout}};
use usbridge_core::{api::{AgentClient, ApiError}, benchmark::{Clock, Figures, Frame, Recording, Tick, streamer_name}, settings::VideoPreferences};
use usbridge_stream::{Recorder, Window, wall_clock};

use super::{ConnectError, News, Screen, Target, choices};
use crate::app::{App, lock};

/// Some streamers take this long to show their first frame.
const FIRST_FRAME: Duration = Duration::from_secs(90);
/// The desktop comes first, and then the picture; neither start is measured.
const SETTLE: Duration = Duration::from_secs(1);
const DRAIN: Duration = Duration::from_millis(100);
const TICK: Duration = Duration::from_secs(1);
const CLOCK: Duration = Duration::from_secs(4);
/// Of these questions for the time, the quickest answer counts.
const QUESTIONS: usize = 6;

#[derive(Debug, thiserror::Error)]
enum BenchError {
    #[error(transparent)]
    Agent(#[from] ApiError),
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("{0}")]
    Stream(String),
    #[error("No picture arrived.")]
    NoPicture,
}

pub struct Plan {
    pub streamers: Vec<String>,
    pub video: VideoPreferences,
    pub window: Duration,
}

/// Lets a benchmark be ended early.
#[derive(Default)]
pub struct Stop {
    asked: Notify,
    /// The session is over, too, and not to come back.
    left: AtomicBool,
}

impl Stop {
    pub fn ask(&self, left: bool) {
        self.left.fetch_or(left, Ordering::Relaxed);
        self.asked.notify_one();
    }

    pub fn has_left(&self) -> bool {
        self.left.load(Ordering::Relaxed)
    }
}

/// What the screen is told: a step in words, or news of the stream.
pub trait Audience: Clone + Send + Sync + 'static {
    fn step(&self, app: &Arc<App>, text: String);
    fn news(&self, app: &Arc<App>, generation: u64, news: News);
}

/// Everything measured until the end, or until it was stopped. The machine has
/// its own streamer back afterwards; the stream itself is up to the caller.
pub async fn run(app: &Arc<App>, target: &Arc<Target>, plan: &Plan, parent: Window, stop: &Stop, audience: &impl Audience) -> Result<Vec<Figures>, ApiError> {
    let agent = target.agent.clone().ok_or(ApiError::Unsupported)?;
    let before = agent.bench_status().await?.active_backend;
    let (done, current) = (Mutex::new(Vec::new()), Mutex::new(before.clone()));
    let work = async {
        agent.bench_prepare().await?;
        for (i, kind) in plan.streamers.iter().enumerate() {
            let step = |what: &str| audience.step(app, format!("{} ({} of {}): {what}", streamer_name(kind), i + 1, plan.streamers.len()));
            *lock(&current) = kind.clone();
            let figures = match one(app, target, &agent, kind, plan, parent, &step, audience).await {
                Ok(recording) => recording.figures(kind),
                Err(error) => {
                    tracing::warn!(target: "bench", kind, %error, "not measured");
                    Figures { streamer: kind.clone(), error: error.to_string(), ..Default::default() }
                }
            };
            tidy(&agent).await;
            lock(&done).push(figures);
        }
        Ok(())
    };
    let result = tokio::select! {
        result = work => result,
        () = stop.asked.notified() => Ok(()),
    };
    tidy(&agent).await;
    if !stop.has_left() {
        super::halt(app);
        app.remote.idle().await;
    }
    if current.into_inner().is_ok_and(|now| now != before) {
        audience.step(app, format!("Starting {} again", streamer_name(&before)));
        if let Err(error) = agent.bench_streamer(&before).await {
            tracing::error!(target: "bench", before, %error, "the machine did not get its streamer back");
            app.notify(format!("Could not start {} again: {error}", streamer_name(&before)));
        }
    }
    result.map(|()| done.into_inner().unwrap_or_default())
}

/// Ends what may still go on at the machine. Nothing going on is no failure.
async fn tidy(agent: &AgentClient) {
    let _ = agent.bench_load_stops().await;
    let _ = agent.bench_picture_stops().await;
}

#[allow(clippy::too_many_arguments)]
async fn one(app: &Arc<App>, target: &Target, agent: &AgentClient, kind: &str, plan: &Plan, parent: Window, step: &impl Fn(&str), audience: &impl Audience) -> Result<Recording, BenchError> {
    super::halt(app);
    step("starting the streamer");
    app.remote.idle().await;
    let switched = agent.bench_streamer(kind).await?;
    step("connecting");
    // It may listen elsewhere, and offer other formats.
    let mut target = target.again(Some(plan.video)).await?;
    target.info = target.info.as_ref().map(choices::for_bench);
    let target = Arc::new(target);
    let (tell, mut news) = unbounded_channel();
    let began = Instant::now();
    let to = audience.clone();
    super::stream(app, target, Screen::Current, parent, move |app, generation, news| {
        let _ = match &news {
            News::Live => tell.send(Ok(())),
            News::Ended => tell.send(Err("The machine ended the stream.".to_owned())),
            News::Failed(why) => tell.send(Err(why.clone())),
            _ => Ok(()),
        };
        // An end is told by whoever waits for it.
        if !matches!(news, News::Ended | News::Failed(_)) {
            to.news(app, generation, news);
        }
    });
    let drawn = || app.remote.media().is_some_and(|m| m.stats().rendered > 0);
    let first = async {
        news.recv().await.unwrap_or_else(|| Err("The stream did not start.".into())).map_err(BenchError::Stream)?;
        while !drawn() {
            sleep(Duration::from_millis(5)).await;
        }
        Ok::<_, BenchError>(())
    };
    timeout(FIRST_FRAME, first).await.map_err(|_| BenchError::NoPicture)??;
    let startup = began.elapsed();
    sleep(SETTLE).await;
    step("starting the test picture");
    agent.bench_picture(plan.video.fps).await?;
    sleep(SETTLE).await;
    step("measuring");
    if let Err(error) = agent.bench_load().await {
        tracing::info!(target: "bench", %error, "the machine's load is not known");
    }
    let mut recording = record(app, agent, plan, &mut news).await?;
    recording.load = agent.bench_load_stops().await.unwrap_or_default();
    (recording.switch_ms, recording.startup_ms) = (switched.switch_ms, startup.as_secs_f64() * 1000.0);
    if recording.frames.is_empty() { Err(BenchError::NoPicture) } else { Ok(recording) }
}

async fn record(app: &App, agent: &AgentClient, plan: &Plan, news: &mut UnboundedReceiver<Result<(), String>>) -> Result<Recording, BenchError> {
    let recorder = Recorder::start();
    let mut recording = Recording { start: recorder.clock(), fps: plan.video.fps, ..Default::default() };
    let clocks = Mutex::new(Vec::new());
    let read = async {
        let until = Instant::now() + plan.window;
        let (mut last, mut ticked) = (None, Instant::now());
        loop {
            sleep(DRAIN).await;
            let frames = recorder.frames();
            recording.frames.extend(frames.iter().map(|f| Frame { bytes: f.bytes, encode_ms: f.encode_ms, complete: f.complete, decoded: f.decoded, captured: f.captured }));
            recording.barcodes.extend(recorder.barcodes());
            let done = Instant::now() >= until;
            if ticked.elapsed() >= TICK || done || last.is_none() {
                ticked = Instant::now();
                let network = app.remote.media().ok_or_else(|| BenchError::Stream(ConnectError::Stopped.to_string()))?.network();
                if let Some(before) = last.replace(network) {
                    recording.ticks.push(Tick {
                        rtt_ms: network.rtt_ms.map(f64::from),
                        packets: network.packets.wrapping_sub(before.packets).into(),
                        lost: network.lost.wrapping_sub(before.lost).into(),
                    });
                }
            }
            if done {
                recording.end = recorder.clock();
                return Ok::<_, BenchError>(());
            }
        }
    };
    let compare = async {
        loop {
            if let Some(clock) = compare_clocks(agent).await {
                lock(&clocks).push(clock);
            }
            sleep(CLOCK).await;
        }
    };
    let broken = async {
        loop {
            match news.recv().await {
                Some(Err(why)) => return why,
                Some(Ok(())) => {}
                None => std::future::pending().await,
            }
        }
    };
    tokio::select! {
        result = read => result?,
        () = compare => {}
        why = broken => return Err(BenchError::Stream(why)),
    }
    recording.clocks = clocks.into_inner().unwrap_or_default();
    Ok(recording)
}

/// How far the machine's clock is ahead, by the question answered quickest.
async fn compare_clocks(agent: &AgentClient) -> Option<Clock> {
    let mut best: Option<(i64, Clock)> = None;
    for _ in 0..QUESTIONS {
        let asked = wall_clock();
        let there = agent.bench_time().await.ok()?;
        let took = wall_clock() - asked;
        let at = asked + took / 2;
        if best.is_none_or(|(quickest, _)| took < quickest) {
            best = Some((took, Clock { at, ahead: (there - at) as f64 }));
        }
    }
    best.map(|(_, clock)| clock)
}
