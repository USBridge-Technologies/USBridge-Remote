//! Pairs with the streamer, has it launch a session, and joins that.

use std::sync::{Arc, atomic::Ordering};

use usbridge_core::gamestream::{LaunchOptions, Step, negotiate};
use usbridge_rt::spawn_blocking;
use usbridge_stream::{SessionConfig, VideoFormats, Window};

use super::{News, listener};
use crate::{app::App, session::{ConnectError, choices, frame::Frame, media::{Media, Request}, prepare::{Screen, prepare}, target::{Target, dial}}};

pub(super) async fn run(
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
        frame: Frame::new((video.width, video.height), target.info.as_ref(), target.kvm, target.places_on_desktop().await),
        video,
        forward,
        turn,
    };
    let listener = listener(app, generation, report);
    let touched = {
        let (app, report) = (app.clone(), report.clone());
        move || report(&app, generation, News::Touched)
    };
    let started = spawn_blocking(move || Media::start(request, listener, touched)).await;
    let media = started.map_err(|_| ConnectError::Stopped)??;
    media.show_local_cursor(local_cursor);
    Ok(media)
}

/// The host would otherwise keep the session for a while.
pub(super) async fn quit(app: &App, target: &Target) {
    if let Ok(client) = dial(app, target).await {
        let _ = client.quit().await;
    }
}
