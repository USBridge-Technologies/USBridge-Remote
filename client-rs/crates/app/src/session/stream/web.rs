//! Asks the agent for a way to the picture that the browser can take.

use std::sync::Arc;

use usbridge_core::{api::{AgentClient, ApiError, browser::Offer}, gamestream::Step, settings::Transport};
use usbridge_stream::{SessionConfig, VideoFormats, Way, Window, has_web_transport};

use super::{News, listener};
use crate::{app::App, session::{ConnectError, choices, media::{Media, Request}, prepare::{Screen, prepare}, target::Target}};

/// Another streamer has nothing for browsers.
fn explained(error: ApiError) -> ConnectError {
    if matches!(error, ApiError::Unsupported) { ConnectError::NoBrowsers } else { error.into() }
}

fn web_rtc(agent: &AgentClient, bitrate_kbps: u32, display_cursor: bool) -> Way {
    let agent = agent.clone();
    Way::WebRtc(Arc::new(move |sdp, codec| {
        let agent = agent.clone();
        Box::pin(async move { agent.offer(&Offer { sdp, codec, bitrate_kbps, display_cursor }).await.map_err(|e| explained(e).to_string()) })
    }))
}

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
    let (local_cursor, remote_cursor) = settings.cursors().shown(target.kvm, false);
    let mut ways = Vec::new();
    if settings.transport != Transport::WebRtc && has_web_transport() {
        match agent.browser_stream().await {
            Ok(place) => ways.push(Way::WebTransport { url: place.url, cert_hash: place.cert_hash }),
            Err(error) if settings.transport == Transport::WebTransport => return Err(explained(error)),
            Err(error) => tracing::info!(target: "video", %error, "no WebTransport here"),
        }
    }
    if settings.transport != Transport::WebTransport {
        ways.push(web_rtc(agent, video.bitrate_kbps, remote_cursor));
    }
    let request = Request {
        config: SessionConfig { ways, formats: VideoFormats::empty(), fps: video.fps, bitrate_kbps: video.bitrate_kbps, show_cursor: remote_cursor },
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
