//! The figures over the picture, and the frame rate on the bar.

use std::{sync::Arc, time::Duration};

use slint::ComponentHandle;
use usbridge_core::{benchmark::streamer_name, settings::StatsOverlay};
use usbridge_rt::Instant;

use super::set;
use crate::{app::App, pages::on, session::note, ui::{AppWindow, Session}};

/// The net graph's tick: a lost packet or a stalled frame shows as its own.
const STATS_INTERVAL: Duration = Duration::from_millis(100);
/// Ticks between updates of the frame rate on the bar.
const LABEL_TICKS: u32 = 10;

/// The sliders of the figures over the picture go in steps, from these on.
const NOTE_STEP: u32 = 5;
const NOTE_SMALLEST: u32 = 40;
const NOTE_LARGEST: u32 = 150;

pub fn show(stats: &StatsOverlay, window: &AppWindow) {
    let global = window.global::<Session>();
    let StatsOverlay { shown, size, background } = *stats;
    global.set_note(shown);
    global.set_note_size(((size.max(NOTE_SMALLEST) - NOTE_SMALLEST) / NOTE_STEP) as i32);
    global.set_note_background((background / NOTE_STEP) as i32);
}

pub(super) fn set_stats(app: &App, window: &AppWindow, change: impl FnOnce(&mut StatsOverlay)) {
    let before = app.settings().stats;
    let mut stats = before;
    change(&mut stats);
    // A slider tells of every movement of the mouse.
    if stats != before {
        set(app, window, |s| s.stats = stats);
        if let Some(media) = app.remote.media() {
            media.show_figures(&stats);
        }
    }
}

pub(super) fn measure(app: &Arc<App>, generation: u64) {
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let status = match app.remote.target().and_then(|t| t.agent.clone()) {
            Some(agent) => agent.bench_status().await.ok(),
            None => None,
        };
        let (streamer, encoder) = status.map_or((String::new(), String::new()), |s| (streamer_name(&s.active_backend).to_owned(), s.gpu));
        let mut last: Option<(Instant, u64, usbridge_stream::Network)> = None;
        let mut ticks = 0;
        loop {
            usbridge_rt::sleep(STATS_INTERVAL).await;
            let Some(media) = app.remote.media().filter(|_| app.remote.is_current(generation)) else { return };
            let (now, stats, network) = (Instant::now(), media.stats(), media.network());
            let Some((then, before, earlier)) = last.replace((now, stats.rendered, network)) else { continue };
            let diff = |now: u32, before: u32| now.wrapping_sub(before);
            let sample = note::Sample {
                rtt_ms: network.rtt_ms.map(|ms| ms as f32),
                rtt_spread_ms: network.rtt_spread_ms as f32,
                jitter_ms: network.jitter_us as f32 / 1000.0,
                buffer_ms: network.buffer_us as f32 / 1000.0,
                host_ms: f32::from(network.host_tenths_ms) / 10.0,
                video: diff(network.video, earlier.video),
                correction: diff(network.correction, earlier.correction),
                recovered: diff(network.recovered, earlier.recovered),
                failed: diff(network.failed, earlier.failed),
                invalid: diff(network.invalid, earlier.invalid),
                frames: stats.rendered.saturating_sub(before).try_into().unwrap_or(u32::MAX),
                seconds: (now - then).as_secs_f32(),
                decode_ms: stats.decode_ms,
                bytes: network.bytes.zip(earlier.bytes).map(|(now, before)| now.saturating_sub(before)),
            };
            let start = || note::Graph { streamer: streamer.clone(), encoder: encoder.clone(), decoder: media.gpu(), ..Default::default() };
            media.add_sample(sample, start, &app.settings().stats);
            ticks += 1;
            if ticks % LABEL_TICKS == 0 {
                let fps = media.fps();
                drop(media);
                app.on_ui(move |_, window| window.global::<Session>().set_stats(format!("{fps:.0} fps").into()));
            }
        }
    });
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_toggle_note, |app, w| set_stats(app, w, |s| s.shown = !s.shown));
    on!(app, window, Session, on_size_note, |app, w, step| set_stats(app, w, |s| s.size = (NOTE_SMALLEST + step.max(0) as u32 * NOTE_STEP).min(NOTE_LARGEST)));
    on!(app, window, Session, on_shade_note, |app, w, step| set_stats(app, w, |s| s.background = (step.max(0) as u32 * NOTE_STEP).min(100)));
}
