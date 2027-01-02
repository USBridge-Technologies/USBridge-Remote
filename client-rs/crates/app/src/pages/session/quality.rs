//! The choices of size, rate, codec and the rest of the picture.

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_core::settings::{Codec, VideoPreferences};

use super::{at, names, start::stream};
use crate::{app::{App, lock}, model, pages::{close_dialog, on}, session::{Screen, choices}, ui::{AppWindow, Session}};

/// What is being chosen; the settings take it over when it is applied.
pub(super) fn draft(app: &App) -> VideoPreferences {
    let target = app.remote.target();
    let info = target.as_ref().and_then(|t| t.info.as_ref());
    choices::fitted(lock(&app.draft).unwrap_or_else(|| app.settings().video), info)
}

fn change(app: &App, window: &AppWindow, change: impl FnOnce(&mut VideoPreferences)) {
    let mut wanted = draft(app);
    change(&mut wanted);
    *lock(&app.draft) = Some(wanted);
    show_choices(app, window);
}

pub(super) fn show_choices(app: &App, window: &AppWindow) {
    let (global, video) = (window.global::<Session>(), draft(app));
    let target = app.remote.target();
    let info = target.as_ref().and_then(|t| t.info.as_ref());
    let size = (video.width, video.height);
    let (sizes, rates, codecs, bitrates) = (choices::sizes(info, size), choices::rates(info, size, video.fps), choices::codecs(info), choices::bitrates(video.codec));
    model::update(&global.get_sizes(), names(&sizes, |(w, h)| format!("{w}×{h}")), |m| global.set_sizes(m));
    global.set_size(at(&sizes, &size));
    model::update(&global.get_rates(), names(&rates, |r| format!("{r} FPS")), |m| global.set_rates(m));
    global.set_rate(at(&rates, &video.fps));
    model::update(&global.get_refresh_rates(), names(&choices::REFRESH_RATES, |r| format!("{r} Hz")), |m| global.set_refresh_rates(m));
    model::update(&global.get_codecs(), names(&codecs, |c| choices::codec_name(*c).into()), |m| global.set_codecs(m));
    global.set_codec(at(&codecs, &video.codec));
    model::update(&global.get_bitrates(), names(bitrates, |b| format!("{b} Mbit/s")), |m| global.set_bitrates(m));
    global.set_bitrate(choices::nearest(bitrates, video.bitrate_kbps / 1000) as i32);
    // A host without an agent says so only when asked for it.
    global.set_hdr_available(video.codec != Codec::H264 && info.is_none_or(|i| i.hdr_available));
    global.set_full_color_available(matches!(video.codec, Codec::H265 | Codec::PyroWave) && info.is_some_and(|i| i.color_444_available));
    global.set_hdr(video.hdr);
    global.set_full_color(video.color_444);
    global.set_buffer(video.playout_buffer.into());
    global.set_smooth_gaps(video.smooth_gaps);
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_apply, |app, w| {
        close_dialog(w);
        if draft(app) != app.settings().video {
            stream(app, w, Screen::Current);
        }
    });
    on!(app, window, Session, on_forget_choices, |app, w| {
        *lock(&app.draft) = None;
        show_choices(app, w);
        close_dialog(w);
    });
    on!(app, window, Session, on_set_size, |app, w, index| {
        let (video, target) = (draft(app), app.remote.target());
        let sizes = choices::sizes(target.as_ref().and_then(|t| t.info.as_ref()), (video.width, video.height));
        if let Some(size) = sizes.get(index as usize) {
            change(app, w, |v| (v.width, v.height) = *size);
        }
    });
    on!(app, window, Session, on_set_rate, |app, w, index| {
        let (video, target) = (draft(app), app.remote.target());
        let rates = choices::rates(target.as_ref().and_then(|t| t.info.as_ref()), (video.width, video.height), video.fps);
        if let Some(rate) = rates.get(index as usize) {
            change(app, w, |v| v.fps = *rate);
        }
    });
    on!(app, window, Session, on_set_codec, |app, w, index| {
        let target = app.remote.target();
        if let Some(codec) = choices::codecs(target.as_ref().and_then(|t| t.info.as_ref())).get(index as usize) {
            change(app, w, |v| v.codec = *codec);
        }
    });
    on!(app, window, Session, on_set_bitrate, |app, w, index| {
        if let Some(bitrate) = choices::bitrates(draft(app).codec).get(index as usize) {
            change(app, w, |v| v.bitrate_kbps = bitrate * 1000);
        }
    });
    on!(app, window, Session, on_set_hdr, |app, w, on| change(app, w, |v| v.hdr = on));
    on!(app, window, Session, on_set_full_color, |app, w, on| change(app, w, |v| v.color_444 = on));
    on!(app, window, Session, on_set_buffer, |app, w, level| change(app, w, |v| v.playout_buffer = level.clamp(0, 4) as u8));
    on!(app, window, Session, on_set_smooth_gaps, |app, w, on| change(app, w, |v| v.smooth_gaps = on));
}
