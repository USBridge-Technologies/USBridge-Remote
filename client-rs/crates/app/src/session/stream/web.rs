//! Asks the agent for a way to the picture that the browser can take.

use std::{sync::{Arc, Weak}, time::Duration};

use futures_util::future::{BoxFuture, FutureExt};
use usbridge_core::{api::{AgentClient, ApiError, Way as Reach, browser::Offer, tunnel::{Line, Tunnel}, types::SyncRequest}, gamestream::Step, settings::Transport, sync::cloud::RelayError};
use usbridge_rt::{Instant, sleep};
use usbridge_stream::{Channel, SessionConfig, VideoFormats, Way, Window, has_web_transport};

use super::{News, listener};
use crate::{app::App, session::{ConnectError, choices, frame::Frame, media::{Media, Request}, prepare::{Screen, prepare}, target::Target}};

/// What a request to the agent goes over.
const LABEL: &str = "api-tunnel";
/// Who is at the machine may take so long to let a guest in.
const PATIENCE: Duration = Duration::from_secs(100);
/// The server takes a limited number of offers for a machine in an hour.
const AGAIN: Duration = Duration::from_secs(5);

/// Another streamer has nothing for browsers.
fn explained(error: ApiError) -> ConnectError {
    if matches!(error, ApiError::Unsupported) { ConnectError::NoBrowsers } else { error.into() }
}

/// Offers to the machine itself, or through the USBridge server where the
/// page cannot reach it.
async fn offer(app: &App, agent: &AgentClient, hw_id: &str, offer: &Offer, waiting: &(impl Fn() + Sync)) -> Result<String, String> {
    if !agent.is_distant() {
        match agent.offer(offer).await {
            Err(ApiError::Unreachable(error)) if !hw_id.is_empty() => {
                tracing::info!(target: "video", error, "not reached by this page itself");
                agent.set_way(Reach::Distant);
            }
            result => return result.map_err(|e| explained(e).to_string()),
        }
    }
    let end = Instant::now() + PATIENCE;
    loop {
        match agent.offer_by_relay(&app.sync.account.cloud, hw_id, offer).await {
            Err(RelayError::Pending) if Instant::now() < end => {
                waiting();
                sleep(AGAIN).await;
            }
            Err(RelayError::Pending) => return Err("Nobody at the computer has let you in. Try again.".into()),
            result => return result.map_err(|e| e.to_string()),
        }
    }
}

/// Requests to the agent go with the stream.
struct Beside(Channel);

impl Line for Beside {
    fn send(&self, bytes: &[u8]) -> bool {
        self.0.send_bytes(bytes)
    }

    fn next(&mut self) -> BoxFuture<'_, Option<Vec<u8>>> {
        self.0.next_bytes().boxed()
    }
}

fn through(media: &Arc<Media>) -> Tunnel {
    let media: Weak<Media> = Arc::downgrade(media);
    Arc::new(move || {
        let opening = media.upgrade().map(|media| media.channel(LABEL));
        async move {
            let channel = opening.ok_or_else(|| ApiError::Unreachable("the stream is over".into()))?.await.ok_or(ApiError::Unsupported)?;
            Ok(Box::new(Beside(channel)) as Box<dyn Line>)
        }
        .boxed()
    })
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
    if !agent.is_distant() {
        prepare(agent, target.info.as_ref(), screen, &video).await?;
    }

    report(app, generation, News::Step(Step::Launching));
    let (local_cursor, remote_cursor) = settings.cursors().shown(target.kvm, false);
    let mut ways = Vec::new();
    if settings.transport != Transport::WebRtc && has_web_transport() && !agent.is_distant() {
        match agent.browser_stream().await {
            Ok(place) => ways.push(Way::WebTransport { url: place.url, cert_hash: place.cert_hash }),
            Err(error) if settings.transport == Transport::WebTransport => return Err(explained(error)),
            Err(error) => tracing::info!(target: "video", %error, "no WebTransport here"),
        }
    }
    // The only one that finds its way through other networks.
    if settings.transport != Transport::WebTransport || agent.is_distant() {
        let (app, agent, hw_id, report) = (app.clone(), agent.clone(), target.hw_id.clone(), report.clone());
        ways.push(Way::WebRtc(Arc::new(move |sdp, codec| {
            let (app, agent, hw_id, report) = (app.clone(), agent.clone(), hw_id.clone(), report.clone());
            Box::pin(async move {
                let wanted = Offer { sdp, codec, bitrate_kbps: video.bitrate_kbps, display_cursor: remote_cursor };
                offer(&app, &agent, &hw_id, &wanted, &|| report(&app, generation, News::Waiting)).await
            })
        })));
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
        frame: Frame::new((video.width, video.height), target.info.as_ref(), target.kvm, target.places_on_desktop().await),
        video,
        forward: None,
        turn,
    };
    let media = usbridge_rt::local(Media::start(request, listener(app, generation, report))).await?;
    media.show_local_cursor(local_cursor);
    if agent.is_distant() {
        agent.set_way(Reach::Tunnel(through(&media)));
        let (agent, guest) = (agent.clone(), target.guest);
        // What could not be asked before. The stream does not wait for it.
        app.runtime.spawn(async move {
            let told = if guest {
                // Says what the guest may do here.
                agent.sync(&SyncRequest::default()).await.map(drop).map_err(ConnectError::from)
            } else {
                prepare(&agent, None, screen, &video).await
            };
            if let Err(error) = told {
                tracing::info!(target: "video", %error, "the machine takes no requests through the stream");
            }
        });
    }
    Ok(media)
}

/// The streamer sees the connection end.
pub(super) async fn quit(_: &App, _: &Target) {}
