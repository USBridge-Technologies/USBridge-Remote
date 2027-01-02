//! Starts the stream, and ends it.

use std::{sync::{Arc, atomic::Ordering}, time::Duration};

use tokio::time::timeout;
use usbridge_core::gamestream::{LaunchOptions, Step, negotiate};
use usbridge_stream::{Event, SessionConfig, VideoFormats, Window};

use super::{ConnectError, choices, media::{Media, Request}, prepare::{Screen, prepare}, target::{Target, dial}};
use crate::app::{App, lock};

const FAREWELL: Duration = Duration::from_millis(1500);

/// News of a session, for the screen.
#[derive(Debug)]
pub enum News {
    Step(Step),
    Live,
    Ended,
    Failed(String),
    Touched,
}

/// Starts the stream, or starts it over with other settings.
pub fn stream(app: &Arc<App>, target: Arc<Target>, screen: Screen, parent: Window, report: impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static) -> u64 {
    let generation = app.remote.next(app);
    lock(&app.remote.state).target = Some(target.clone());
    let this = app.clone();
    let task = app.runtime.spawn(async move {
        let news = |news| report(&this, generation, news);
        match run(&this, &target, screen, parent, generation, &report).await {
            Ok(media) => {
                let mut state = lock(&this.remote.state);
                if state.generation == generation {
                    state.media = Some(media);
                    drop(state);
                    news(News::Live);
                } else {
                    drop(state);
                    this.runtime.spawn_blocking(move || media.stop());
                }
            }
            Err(error) => {
                tracing::warn!(target: "video", %error, "could not connect");
                news(News::Failed(error.to_string()));
            }
        }
    });
    app.remote.keep(generation, task.abort_handle());
    generation
}

async fn run(
    app: &Arc<App>,
    target: &Target,
    screen: Screen,
    parent: Window,
    generation: u64,
    report: &(impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static),
) -> Result<Arc<Media>, ConnectError> {
    report(app, generation, News::Step(Step::Contacting));
    // The one before has to be over, or the host would only resume it.
    let turn = app.remote.turn.clone().lock_owned().await;
    let settings = app.settings();
    let video = choices::fitted(target.video.unwrap_or(settings.video), target.info.as_ref());
    if let Some(agent) = &target.agent {
        prepare(agent, target.info.as_ref(), screen, &video).await?;
    }

    let client = dial(app, target).await?;
    let stock = target.agent.is_none();
    let (local_cursor, remote_cursor) = settings.cursors().shown(target.kvm, false);
    let options = LaunchOptions {
        app_id: app.remote.app.load(Ordering::Relaxed),
        width: video.width,
        height: video.height,
        fps: video.fps,
        show_cursor: (!stock).then_some(remote_cursor),
        extra: if stock && video.hdr { vec![("hdrMode".into(), "1".into())] } else { Vec::new() },
    };
    let pairing = app.remote.pairing.lock().await;
    let launched = negotiate(&client, target.agent.as_ref(), options, |step| report(app, generation, News::Step(step))).await?;
    drop(pairing);

    let (address, rtsp, forward) = app.tailnet.session(&target.host, &launched.session.rtsp_url).await.ok_or(ConnectError::NoTailnet)?;
    let request = Request {
        config: SessionConfig {
            address,
            app_version: launched.info.app_version,
            gfe_version: launched.info.gfe_version,
            rtsp_url: format!("rtsp://{rtsp}"),
            codec_support: launched.info.codec_modes.cast_signed(),
            formats: VideoFormats::empty(),
            width: video.width.try_into().unwrap_or(u16::MAX),
            height: video.height.try_into().unwrap_or(u16::MAX),
            fps: video.fps.try_into().unwrap_or(u16::MAX),
            bitrate_kbps: video.bitrate_kbps,
            key: launched.session.key,
            key_id: launched.session.key_id,
            playout_buffer: video.playout_buffer.into(),
        },
        parent,
        vsync: settings.sync_frames_to_display,
        smooth_gaps: video.smooth_gaps,
        muted: settings.audio_muted,
        swap_win_alt: settings.swap_win_alt,
        // Others are not told, and show theirs.
        remote_cursor: stock || remote_cursor,
        kvm: target.kvm,
        video,
        forward,
        turn,
    };
    let listener = {
        let (app, report) = (app.clone(), report.clone());
        move |event| match event {
            Event::Ended { error } => {
                tracing::info!(target: "video", error, "the host ended the stream");
                report(&app, generation, if error == 0 { News::Ended } else { News::Failed(ConnectError::Stopped.to_string()) });
            }
            event => tracing::debug!(target: "video", ?event, "stream"),
        }
    };
    let touched = {
        let (app, report) = (app.clone(), report.clone());
        move || report(&app, generation, News::Touched)
    };
    let started = tokio::task::spawn_blocking(move || Media::start(request, listener, touched)).await;
    let media = started.map_err(|_| ConnectError::Stopped)??;
    media.show_local_cursor(local_cursor);
    Ok(media)
}

/// Stops the stream but stays with the machine.
pub fn halt(app: &App) {
    app.remote.next(app);
}

/// Leaves the machine and lets it put its screens back.
pub fn close(app: &Arc<App>) {
    app.remote.next(app);
    let Some(target) = lock(&app.remote.state).target.take() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        // After the stream itself, or the host counts a lost client.
        let _turn = app.remote.turn.lock().await;
        let quit = async {
            dial(&app, &target).await.ok()?.quit().await.ok()
        };
        let _ = timeout(FAREWELL, quit).await;
        if let Some(agent) = &target.agent {
            let _ = timeout(FAREWELL, agent.end_video_session()).await;
        }
    });
}
