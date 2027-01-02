//! Comparing the streamers of a machine, and what came of it.

use std::{sync::Arc, time::Duration};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use usbridge_core::{activity::{Category, Entry}, api::types::VideoInfo, benchmark::{History, Report, Topic, streamer_name}};
use usbridge_stream::Window;

use super::{on, open_dialog};
use crate::{
    app::{App, lock},
    model,
    platform::window_handle,
    session::{self, News, Screen, Target, bench::{self, Audience, Plan, Stop}, choices},
    ui::{AppWindow, Bench as Global, BenchBar, BenchFigure, BenchRun, BenchStreamer, BenchTopic, Dialog, Host, HostPage, Session, SessionPhase},
};

/// In seconds, for each streamer.
const WINDOWS: [u64; 4] = [15, 30, 60, 120];
#[cfg(not(target_arch = "wasm32"))]
/// To put the machine's streamer back when the app is closed.
const FAREWELL: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct Bench {
    history: History,
    /// The report on screen.
    shown: usize,
    running: Option<(Arc<Stop>, usbridge_rt::JoinHandle<()>)>,
}

impl Bench {
    pub fn new(history: History) -> Self {
        Self { history, ..Default::default() }
    }
}

pub fn is_running(app: &App) -> bool {
    lock(&app.bench).running.is_some()
}

fn stop(app: &App, left: bool) {
    if let Some((stop, _)) = &lock(&app.bench).running {
        stop.ask(left);
    }
}

/// The session ends, and a benchmark with it.
pub fn leave(app: &App) {
    stop(app, true);
}

#[cfg(not(target_arch = "wasm32"))]
/// The app ends. Waits until the machine has its streamer back.
pub fn finish(app: &App) {
    let running = lock(&app.bench).running.take();
    if let Some((stop, work)) = running {
        stop.ask(true);
        let _ = app.runtime.block_on(async { usbridge_rt::timeout(FAREWELL, work).await });
    }
}

fn list<T: Clone + 'static>(all: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(all.collect::<VecModel<_>>())
}

fn texts(all: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    list(all.into_iter().map(SharedString::from))
}

fn topic(topic: BenchTopic) -> Topic {
    match topic {
        BenchTopic::Smoothness => Topic::Smoothness,
        BenchTopic::Latency => Topic::Latency,
        BenchTopic::Load => Topic::Load,
        BenchTopic::Startup => Topic::Startup,
        BenchTopic::Overview | BenchTopic::History => Topic::Overview,
    }
}

/// What the page says about a report.
pub fn fill(window: &AppWindow, report: Option<&Report>) {
    let global = window.global::<Global>();
    let Some(report) = report else {
        global.set_when(SharedString::default());
        return global.set_figures(ModelRc::default());
    };
    global.set_when(report.title().into());
    global.set_setup(report.setup.as_str().into());
    global.set_failures(texts(report.results.iter().filter(|r| !r.error.is_empty()).map(|r| format!("{}: {}", streamer_name(&r.streamer), r.error))));
    let figure = |c: usbridge_core::benchmark::Comparison| BenchFigure {
        target: if c.title == "Average FPS" { format!("Target {}", report.fps) } else { String::new() }.into(),
        title: c.title.into(),
        differ: c.differ,
        bars: list(c.bars.into_iter().map(|b| BenchBar { name: b.streamer.into(), value: b.value.into(), share: b.share * 100.0, best: b.best })),
    };
    global.set_figures(list(report.compare(topic(global.get_topic())).into_iter().map(figure)));
}

fn show(app: &App, window: &AppWindow) {
    let bench = lock(&app.bench);
    let run = |r: &Report| {
        let streamers = r.results.iter().map(|f| streamer_name(&f.streamer)).collect::<Vec<_>>().join(", ");
        BenchRun { when: r.title().into(), setup: format!("{} · {}", r.machine, r.setup).into(), streamers: streamers.into() }
    };
    let global = window.global::<Global>();
    model::update(&global.get_runs(), bench.history.reports.iter().map(run).collect(), |m| global.set_runs(m));
    global.set_shown(bench.shown as i32);
    fill(window, bench.history.reports.get(bench.shown));
}

fn offered(app: &App) -> Option<VideoInfo> {
    app.remote.target().and_then(|t| t.info.as_ref().map(choices::for_bench))
}

/// The sizes, and the rates of the one that is chosen.
fn show_modes(app: &App, window: &AppWindow, size: (u32, u32), fps: u32) {
    let (global, info) = (window.global::<Global>(), offered(app));
    let (sizes, rates) = (choices::sizes(info.as_ref(), size), choices::rates(info.as_ref(), size, fps));
    global.set_sizes(texts(sizes.iter().map(|(w, h)| format!("{w}×{h}"))));
    global.set_size(sizes.iter().position(|s| *s == size).unwrap_or(0) as i32);
    global.set_rates(texts(rates.iter().map(|r| format!("{r} FPS"))));
    global.set_rate(choices::nearest(&rates, fps) as i32);
}

/// Size and rate as they are chosen in the dialog.
fn chosen(app: &App, window: &AppWindow) -> ((u32, u32), u32) {
    let (global, info) = (window.global::<Global>(), offered(app));
    let video = choices::fitted(app.settings().video, info.as_ref());
    let at = |index: i32| index.max(0) as usize;
    let size = choices::sizes(info.as_ref(), (video.width, video.height)).get(at(global.get_size())).copied().unwrap_or((video.width, video.height));
    let rate = choices::rates(info.as_ref(), size, video.fps).get(at(global.get_rate())).copied().unwrap_or(video.fps);
    (size, rate)
}

fn set_size(app: &App, window: &AppWindow, index: i32) {
    let (_, fps) = chosen(app, window);
    window.global::<Global>().set_size(index);
    let (size, _) = chosen(app, window);
    show_modes(app, window, size, fps);
}

/// Asks which streamers there are, and how to compare them.
fn ask(app: &Arc<App>, window: &AppWindow) {
    open_dialog(window, Dialog::Benchmark);
    if is_running(app) {
        return;
    }
    let (global, session) = (window.global::<Global>(), window.global::<Session>());
    let video = choices::fitted(app.settings().video, offered(app).as_ref());
    show_modes(app, window, (video.width, video.height), video.fps);
    global.set_codec(session.get_codec());
    global.set_streamers(ModelRc::default());
    global.set_problem(SharedString::default());
    let Some(agent) = app.remote.target().and_then(|t| t.agent.clone()) else {
        return global.set_problem("This needs the USBridge agent on the machine.".into());
    };
    global.set_loading(true);
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let status = agent.bench_status().await;
        app.on_ui(move |_, window| {
            let global = window.global::<Global>();
            global.set_loading(false);
            match status {
                Ok(status) => {
                    let streamer = |id: &String| BenchStreamer { id: id.as_str().into(), name: streamer_name(id).into(), on: true };
                    global.set_streamers(list(status.available_backends.iter().map(streamer)));
                }
                Err(error) => global.set_problem(error.to_string().into()),
            }
        });
    });
}

/// How it was asked for, in words and for the stream.
fn plan(app: &App, window: &AppWindow) -> (Plan, String) {
    let global = window.global::<Global>();
    let info = offered(app);
    let info = info.as_ref();
    let mut video = choices::fitted(app.settings().video, info);
    let at = |index: i32| index.max(0) as usize;
    ((video.width, video.height), video.fps) = chosen(app, window);
    video.codec = choices::codecs(info).get(at(global.get_codec())).copied().unwrap_or(video.codec);
    let video = choices::fitted(video, info);
    let seconds = WINDOWS[at(global.get_seconds()).min(WINDOWS.len() - 1)];
    let streamers = global.get_streamers().iter().filter(|s| s.on).map(|s| s.id.to_string()).collect();
    let words = format!("{}×{} · {} fps · {seconds} s · {}", video.width, video.height, video.fps, choices::codec_name(video.codec));
    (Plan { streamers, video, window: Duration::from_secs(seconds) }, words)
}

#[derive(Clone)]
struct Screenful;

impl Audience for Screenful {
    fn step(&self, app: &Arc<App>, text: String) {
        app.on_ui(move |app, window| {
            window.global::<Global>().set_progress(text.as_str().into());
            // Over a running stream it is only to be found in the dialog.
            if app.remote.media().is_none() && app.remote.target().is_some() {
                super::session::show(window, SessionPhase::Connecting, text);
            }
        });
    }

    fn news(&self, app: &Arc<App>, generation: u64, news: News) {
        super::session::report(app, generation, news);
    }
}

fn start(app: &Arc<App>, window: &AppWindow) {
    let (Some(target), Some(parent)) = (app.remote.target(), window_handle(window)) else { return };
    let (plan, setup) = plan(app, window);
    if plan.streamers.is_empty() || is_running(app) {
        return;
    }
    super::close_dialog(window);
    super::session::release_mouse(app, window);
    let host = window.global::<Host>();
    host.invoke_open(HostPage::Control);
    let global = window.global::<Global>();
    global.set_running(true);
    global.set_progress("Getting ready".into());
    let machine = window.global::<Session>().get_machine().to_string();
    app.record(Entry::user(Category::Device, "Started a benchmark", machine.as_str()));
    let stop = Arc::new(Stop::default());
    let work = app.runtime.spawn({
        let (app, stop) = (app.clone(), stop.clone());
        async move {
            let results = bench::run(&app, &target, &plan, parent, &stop, &Screenful).await;
            // The user's own stream again, unless they are gone.
            let again = if stop.has_left() { None } else { target.again(None).await.ok() };
            let left = stop.has_left();
            app.on_ui(move |app, window| {
                lock(&app.bench).running = None;
                window.global::<Global>().set_running(false);
                if !left {
                    resume(app, window, again, parent);
                }
                match results {
                    Ok(results) if !results.is_empty() => {
                        let report = Report { at: chrono::Utc::now(), machine, setup, fps: plan.video.fps, results };
                        present(app, window, report, left);
                    }
                    Ok(_) => {}
                    Err(error) => app.notify(format!("The benchmark did not start: {error}")),
                }
            });
        }
    });
    lock(&app.bench).running = Some((stop, work));
}

fn resume(app: &Arc<App>, window: &AppWindow, target: Option<Target>, parent: Window) {
    let Some(target) = target else {
        return super::session::show(window, SessionPhase::Failed, "The machine does not answer after the benchmark.");
    };
    super::session::show(window, SessionPhase::Connecting, "Connecting…");
    session::stream(app, Arc::new(target), Screen::Current, parent, super::session::report);
}

fn present(app: &Arc<App>, window: &AppWindow, report: Report, left: bool) {
    {
        let mut bench = lock(&app.bench);
        if let Err(error) = bench.history.add(report, &app.storage) {
            tracing::error!(target: "storage", %error, "could not save the benchmark");
        }
        bench.shown = 0;
    }
    window.global::<Global>().set_topic(BenchTopic::Overview);
    show(app, window);
    if !left {
        window.global::<Host>().invoke_open(HostPage::Benchmark);
    }
}

fn download(app: &Arc<App>) {
    let text = {
        let bench = lock(&app.bench);
        bench.history.reports.get(bench.shown).map(serde_json::to_string_pretty)
    };
    match text {
        Some(Ok(text)) => super::export(app, "usbridge-benchmark", "json", &text),
        Some(Err(error)) => app.notify(format!("Could not save: {error}")),
        None => {}
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    show(app, window);
    window.global::<Global>().set_windows(texts(WINDOWS.map(|s| if s < 60 { format!("{s} s") } else { format!("{} min", s / 60) })));
    on!(app, window, Global, on_ask, |app, w| ask(app, w));
    on!(app, window, Global, on_start, |app, w| start(app, w));
    on!(app, window, Global, on_stop, |app, w| {
        w.global::<Global>().set_progress("Stopping…".into());
        stop(app, false);
    });
    on!(app, window, Global, on_set_size, |app, w, index| set_size(app, w, index));
    on!(app, window, Global, on_choose, |_app, w, index, on| {
        let streamers = w.global::<Global>().get_streamers();
        if let Some(streamer) = streamers.row_data(index as usize) {
            streamers.set_row_data(index as usize, BenchStreamer { on, ..streamer });
        }
    });
    on!(app, window, Global, on_look, |app, w, topic| {
        w.global::<Global>().set_topic(topic);
        show(app, w);
    });
    on!(app, window, Global, on_show, |app, w, run| {
        lock(&app.bench).shown = run.max(0) as usize;
        w.global::<Global>().set_topic(BenchTopic::Overview);
        show(app, w);
    });
    on!(app, window, Global, on_download, |app, _w| download(app));
}
