//! Asks the agent where browsers find the picture, and goes there.

use std::sync::Arc;

use usbridge_core::{api::ApiError, gamestream::Step};
use usbridge_stream::{SessionConfig, VideoFormats, Window};

use super::{News, listener};
use crate::{app::App, session::{ConnectError, choices, media::{Media, Request}, prepare::{Screen, prepare}, target::Target}};

pub(super) async fn run(
    app: &Arc<App>,
    target: &Target,
    screen: Screen,
    parent: Window,
    generation: u64,
    report: &(impl Fn(&Arc<App>, u64, News) + Clone + Send + Sync + 'static),
) -> Result<Arc<Media>, ConnectError> {
    report(app, generation, News::Step(Step::Contacting));
    let turn = app.remote.turn.clone().lock_owned().await;
    let settings = app.settings();
    let video = choices::fitted(target.video.unwrap_or(settings.video), target.info.as_ref());
    let agent = target.agent.as_ref().ok_or(ConnectError::NeedsAgent)?;
    prepare(agent, target.info.as_ref(), screen, &video).await?;

    report(app, generation, News::Step(Step::Launching));
    let place = agent.browser_stream().await.map_err(|error| if matches!(error, ApiError::Unsupported) { ConnectError::NoBrowsers } else { error.into() })?;
    let (local_cursor, remote_cursor) = settings.cursors().shown(target.kvm, false);
    let request = Request {
        config: SessionConfig { url: place.url, cert_hash: place.cert_hash, formats: VideoFormats::empty(), fps: video.fps, bitrate_kbps: video.bitrate_kbps, show_cursor: remote_cursor },
        parent,
        vsync: settings.sync_frames_to_display,
        smooth_gaps: video.smooth_gaps,
        muted: settings.audio_muted,
        swap_win_alt: settings.swap_win_alt,
        remote_cursor,
        kvm: target.kvm,
        video,
        forward: None,
        turn,
    };
    let media = usbridge_rt::local(Media::start(request, listener(app, generation, report))).await?;
    media.show_local_cursor(local_cursor);
    Ok(media)
}

/// The streamer sees the connection end.
pub(super) async fn quit(_: &App, _: &Target) {}
