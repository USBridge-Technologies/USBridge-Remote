//! The screen of a connection to one machine.

use std::{cell::RefCell, sync::Arc, time::{Duration, Instant}};

use slint::{ComponentHandle, SharedString};
use usbridge_core::{activity::{Category, Entry}, api::Capability, connection::{Route, SavedConnection}, gamestream::Step, settings::{Codec, VideoPreferences}};
use usbridge_stream::video::{Hole, Rect};

use super::{on, open_dialog};
use crate::{
    app::{App, lock},
    model,
    platform::{self, KeyGrab, MouseCapture, WindowEvent, window_handle},
    session::{self, News, Screen, Target, VirtualScreen, choices, keyboard::Hotkey, touch::{Finger, Touch}},
    ui::{AppWindow, Dialog, Host, HostPage, Session, SessionMenu, SessionPhase, Shell, TouchPhase},
};

const STATS_INTERVAL: Duration = Duration::from_secs(1);
const MENU_RADIUS: f32 = 8.0;

/// Hooks of the system that belong to the UI thread.
#[derive(Default)]
struct Hooks {
    mouse: Option<MouseCapture>,
    keys: Option<KeyGrab>,
}

/// Where video goes, as the screen last said, in logical pixels.
#[derive(Default, Clone, Copy)]
struct Layout {
    room: Option<[f32; 4]>,
    cover: Option<[f32; 4]>,
}

thread_local! {
    static HOOKS: RefCell<Hooks> = RefCell::default();
    static LAYOUT: RefCell<Layout> = RefCell::default();
    static TOUCH: RefCell<Touch> = RefCell::default();
}

fn physical([x, y, width, height]: [f32; 4], scale: f32) -> Rect {
    let edge = |v: f32| (v * scale).round() as i32;
    // From edges, so neighbours neither overlap nor leave a gap.
    Rect { x: edge(x), y: edge(y), width: edge(x + width) - edge(x), height: edge(y + height) - edge(y) }
}

fn arrange(app: &App, window: &AppWindow) {
    if let Some(media) = app.remote.media() {
        let scale = window.window().scale_factor();
        let Layout { room, cover } = LAYOUT.with_borrow(|l| *l);
        let cover = cover.map(|c| Hole { area: physical(c, scale), radius: (MENU_RADIUS * scale) as i32 });
        media.arrange(room.map(|r| physical(r, scale)), cover);
    }
}

fn names<T>(values: &[T], name: impl Fn(&T) -> String) -> Vec<SharedString> {
    values.iter().map(|v| name(v).into()).collect()
}

fn at<T: PartialEq>(values: &[T], value: &T) -> i32 {
    values.iter().position(|v| v == value).unwrap_or(0) as i32
}

/// What is being chosen; the settings take it over when it is applied.
fn draft(app: &App) -> VideoPreferences {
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

fn show_choices(app: &App, window: &AppWindow) {
    let (global, video) = (window.global::<Session>(), draft(app));
    let target = app.remote.target();
    let info = target.as_ref().and_then(|t| t.info.as_ref());
    let size = (video.width, video.height);
    let (sizes, rates, codecs, bitrates) = (choices::sizes(info, size), choices::rates(info, size, video.fps), choices::codecs(info), choices::bitrates(video.codec));
    global.set_sizes(model::update(global.get_sizes(), names(&sizes, |(w, h)| format!("{w}×{h}"))));
    global.set_size(at(&sizes, &size));
    global.set_rates(model::update(global.get_rates(), names(&rates, |r| format!("{r} FPS"))));
    global.set_rate(at(&rates, &video.fps));
    global.set_refresh_rates(model::update(global.get_refresh_rates(), names(&choices::RATES, |r| format!("{r} Hz"))));
    global.set_codecs(model::update(global.get_codecs(), names(&codecs, |c| choices::codec_name(*c).into())));
    global.set_codec(at(&codecs, &video.codec));
    global.set_bitrates(model::update(global.get_bitrates(), names(bitrates, |b| format!("{b} Mbit/s"))));
    global.set_bitrate(choices::nearest(bitrates, video.bitrate_kbps / 1000) as i32);
    // A host without an agent says so only when asked for it.
    global.set_hdr_available(video.codec != Codec::H264 && info.is_none_or(|i| i.hdr_available));
    global.set_full_color_available(matches!(video.codec, Codec::H265 | Codec::PyroWave) && info.is_some_and(|i| i.color_444_available));
    global.set_hdr(video.hdr);
    global.set_full_color(video.color_444);
    global.set_buffer(video.playout_buffer.into());
    global.set_smooth_gaps(video.smooth_gaps);
}

fn show_switches(app: &App, window: &AppWindow) {
    let (global, settings) = (window.global::<Session>(), app.settings());
    global.set_muted(settings.audio_muted);
    global.set_remote_cursor(settings.show_remote_cursor);
    global.set_can_capture(!cfg!(target_os = "android"));
}

fn show(window: &AppWindow, phase: SessionPhase, status: impl Into<SharedString>) {
    let global = window.global::<Session>();
    global.set_phase(phase);
    global.set_status(status.into());
    global.set_pin(SharedString::default());
    global.set_menu(SessionMenu::None);
}

pub fn open(app: &Arc<App>, window: &AppWindow, connection: SavedConnection) {
    let global = window.global::<Session>();
    global.set_machine(connection.name.as_str().into());
    global.set_route(if connection.effective_route() == Route::Tailscale { "Tailscale" } else { "LAN" }.into());
    global.set_stats(SharedString::default());
    show(window, SessionPhase::Finding, "Looking for the machine…");
    show_switches(app, window);
    *lock(&app.draft) = None;
    *lock(&app.opened) = Some(connection.clone());
    session::open(app, connection, |app, generation, result| {
        app.on_ui(move |app, window| {
            if !app.remote.is_current(generation) {
                return;
            }
            match result {
                Ok(target) => offer(app, window, &target),
                Err(error) => show(window, SessionPhase::Failed, error.to_string()),
            }
        });
    });
}

/// Asks how to stream.
fn offer(app: &Arc<App>, window: &AppWindow, target: &Target) {
    super::host::meet(app, window);
    let global = window.global::<Session>();
    let can = |capability| target.agent.as_ref().is_some_and(|a| a.can(capability));
    global.set_can_virtual(target.info.as_ref().is_some_and(|i| i.virtual_display_supported) && can(Capability::Display));
    global.set_can_be_main(can(Capability::DisplayMain));
    global.set_can_be_only(can(Capability::DisplayExclusive));
    show_choices(app, window);
    global.set_refresh(choices::nearest(&choices::RATES, draft(app).fps) as i32);
    show(window, SessionPhase::Ready, "");
    open_dialog(window, Dialog::StartStream);
}

fn stream(app: &Arc<App>, window: &AppWindow, screen: Screen) {
    let Some(target) = app.remote.target() else { return };
    let Some(parent) = window_handle(window) else { return show(window, SessionPhase::Failed, "This window cannot show video.") };
    let video = draft(app);
    app.change_settings(|s| s.video = video);
    *lock(&app.draft) = None;
    show_choices(app, window);
    release_mouse(app, window);
    show(window, SessionPhase::Connecting, "Connecting…");
    session::stream(app, target, screen, parent, report);
}

/// Another screen was selected: the stream has to start anew to show it.
pub fn start_over(app: &Arc<App>, window: &AppWindow) {
    if window.global::<Session>().get_phase() == SessionPhase::Live {
        stream(app, window, Screen::Current);
    }
}

/// A page about the machine covers the picture, or no longer does.
pub fn page_opened(app: &App, window: &AppWindow, picture: bool) {
    if !picture {
        release_mouse(app, window);
        if let Some(media) = app.remote.media() {
            media.release_keys();
        }
    }
}

/// Comes from any thread.
fn report(app: &Arc<App>, generation: u64, news: News) {
    app.on_ui(move |app, window| {
        if app.remote.is_current(generation) {
            tell(app, window, generation, news);
        }
    });
}

fn tell(app: &Arc<App>, window: &AppWindow, generation: u64, news: News) {
    match news {
        News::Step(Step::Contacting) => show(window, SessionPhase::Connecting, "Contacting the streamer…"),
        News::Step(Step::Pairing) => show(window, SessionPhase::Connecting, "Pairing…"),
        News::Step(Step::Launching) => show(window, SessionPhase::Connecting, "Starting the stream…"),
        News::Step(Step::EnterPin(pin)) => {
            show(window, SessionPhase::Connecting, "Waiting for the machine to accept this client.");
            window.global::<Session>().set_pin(pin.into());
        }
        News::Live => {
            show(window, SessionPhase::Live, "");
            app.record(Entry::user(Category::Connection, "Connected", window.global::<Session>().get_machine().as_str()));
            set_fullscreen(app, window, window.window().is_fullscreen());
            measure(app, generation);
        }
        News::Ended => stopped(app, window, "The machine ended the stream."),
        News::Failed(reason) => stopped(app, window, reason),
        News::Touched => window.global::<Session>().set_menu(SessionMenu::None),
    }
}

fn stopped(app: &Arc<App>, window: &AppWindow, reason: impl Into<SharedString>) {
    leave_modes(app, window);
    session::halt(app);
    window.global::<Session>().set_stats(SharedString::default());
    show(window, SessionPhase::Failed, reason);
}

fn measure(app: &Arc<App>, generation: u64) {
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let mut last = None;
        loop {
            tokio::time::sleep(STATS_INTERVAL).await;
            let Some(media) = app.remote.media().filter(|_| app.remote.is_current(generation)) else { return };
            let (now, drawn) = (Instant::now(), media.stats().rendered);
            drop(media);
            if let Some((then, before)) = last.replace((now, drawn)) {
                let fps = drawn.saturating_sub(before) as f64 / (now - then).as_secs_f64();
                app.on_ui(move |_, window| window.global::<Session>().set_stats(format!("{fps:.0} fps").into()));
            }
        }
    });
}

fn disconnect(app: &Arc<App>, window: &AppWindow) {
    leave_modes(app, window);
    super::close_dialog(window);
    let global = window.global::<Session>();
    if global.get_phase() == SessionPhase::Live {
        app.record(Entry::user(Category::Connection, "Disconnected", global.get_machine().as_str()));
    }
    super::host::leave(app, window);
    session::close(app);
    show(window, SessionPhase::Closed, "");
}

fn leave_modes(app: &App, window: &AppWindow) {
    release_mouse(app, window);
    set_fullscreen(app, window, false);
}

fn release_mouse(app: &App, window: &AppWindow) {
    if HOOKS.with_borrow_mut(|h| h.mouse.take()).is_some() {
        window.global::<Session>().set_mouse_captured(false);
        if let Some(media) = app.remote.media() {
            media.set_relative(false);
            media.set_cursor_visible(!app.settings().show_remote_cursor);
        }
    }
}

fn toggle_capture(app: &Arc<App>, window: &AppWindow) {
    if HOOKS.with_borrow(|h| h.mouse.is_some()) {
        return release_mouse(app, window);
    }
    let (Some(media), Some(handle)) = (app.remote.media(), window_handle(window)) else { return };
    let to = Arc::downgrade(&media);
    let capture = MouseCapture::start(handle, move |event| {
        if let Some(media) = to.upgrade() {
            media.captured(event);
        }
    });
    if capture.is_none() {
        return app.notify("The mouse could not be captured.");
    }
    media.set_relative(true);
    media.set_cursor_visible(false);
    HOOKS.with_borrow_mut(|h| h.mouse = capture);
    window.global::<Session>().set_mouse_captured(true);
    app.notify("Mouse captured. Ctrl+Alt+Shift+Z releases it.");
}

fn set_fullscreen(app: &App, window: &AppWindow, on: bool) {
    if window.window().is_fullscreen() != on {
        window.window().set_fullscreen(on);
        platform::fullscreen_changed(on);
    }
    window.global::<Session>().set_fullscreen(on);
    let media = app.remote.media();
    if let Some(media) = &media {
        media.set_keyboard(|k| k.fullscreen = on);
    }
    let grab = match (media.filter(|_| on), window_handle(window)) {
        (Some(media), Some(handle)) => {
            // The old one goes first: only one can exist.
            HOOKS.with_borrow_mut(|h| h.keys = None);
            let (app, media) = (app.me(), Arc::downgrade(&media));
            KeyGrab::start(handle, move |key, pressed| {
                let hotkey = media.upgrade().and_then(|m| m.key(key, pressed));
                if let (Some(app), Some(hotkey)) = (app.upgrade(), hotkey) {
                    app.on_ui(move |app, window| act(app, window, hotkey));
                }
            })
        }
        _ => None,
    };
    HOOKS.with_borrow_mut(|h| h.keys = grab);
}

fn act(app: &Arc<App>, window: &AppWindow, hotkey: Hotkey) {
    match hotkey {
        Hotkey::Quit => disconnect(app, window),
        Hotkey::Fullscreen => set_fullscreen(app, window, !window.window().is_fullscreen()),
        Hotkey::LeaveFullscreen => set_fullscreen(app, window, false),
        Hotkey::MouseMode => toggle_capture(app, window),
        Hotkey::ReleaseMouse => release_mouse(app, window),
        Hotkey::Cursor => toggle_cursor(app, window),
        Hotkey::TypeClipboard => type_clipboard(app),
    }
}

/// The streamer has no call for it, only the combination.
fn toggle_cursor(app: &App, window: &AppWindow) {
    if let Some(media) = app.remote.media() {
        // Ctrl+Alt+Shift+N.
        media.press_together(&[0xA2, 0xA4, 0xA0, b'N']);
        app.change_settings(|s| s.show_remote_cursor = !s.show_remote_cursor);
        show_switches(app, window);
        if HOOKS.with_borrow(|h| h.mouse.is_none()) {
            media.set_cursor_visible(!app.settings().show_remote_cursor);
        }
    }
}

fn type_clipboard(app: &Arc<App>) {
    let Some(media) = app.remote.media() else { return };
    match platform::read_text() {
        Some(text) => media.text(&text),
        None => app.notify("There is no text in the clipboard."),
    }
}

/// Before the UI toolkit acts on it. Returns whether that is not to happen.
fn on_window_event(app: &Arc<App>, window: &AppWindow, event: WindowEvent) -> bool {
    let Some(media) = app.remote.media() else { return false };
    match event {
        WindowEvent::Key { key, pressed } => {
            let busy = window.global::<Shell>().get_dialog() != Dialog::None || window.global::<Session>().get_menu() != SessionMenu::None || window.global::<Host>().get_page() != HostPage::Control;
            if busy && pressed {
                return false;
            }
            let hotkey = key.and_then(|key| media.key(key, pressed));
            drop(media);
            if let Some(hotkey) = hotkey {
                act(app, window, hotkey);
            }
            return !busy;
        }
        WindowEvent::FocusLost => {
            media.release_keys();
            release_mouse(app, window);
        }
        // After the toolkit has taken the new scale over.
        WindowEvent::Rescaled => app.on_ui(|app, window| arrange(app, window)),
    }
    false
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    let (this, weak) = (app.clone(), window.as_weak());
    platform::on_window_event(window, move |event| weak.upgrade().is_some_and(|window| on_window_event(&this, &window, event)));

    on!(app, window, Session, on_start, |app, w, virtual_screen| {
        let global = w.global::<Session>();
        let screen = if virtual_screen {
            Screen::Virtual(VirtualScreen {
                refresh: choices::RATES[(global.get_refresh().max(0) as usize).min(choices::RATES.len() - 1)],
                primary: global.get_can_be_main() && global.get_virtual_main(),
                exclusive: global.get_can_be_only() && global.get_virtual_only(),
            })
        } else {
            Screen::Physical
        };
        super::close_dialog(w);
        stream(app, w, screen);
    });
    on!(app, window, Session, on_retry, |app, w| {
        let opened = lock(&app.opened).clone();
        match opened {
            _ if app.remote.target().is_some() => stream(app, w, Screen::Current),
            Some(connection) => open(app, w, connection),
            None => disconnect(app, w),
        }
    });
    on!(app, window, Session, on_apply, |app, w| {
        super::close_dialog(w);
        if draft(app) != app.settings().video {
            stream(app, w, Screen::Current);
        }
    });
    on!(app, window, Session, on_forget_choices, |app, w| {
        *lock(&app.draft) = None;
        show_choices(app, w);
        super::close_dialog(w);
    });
    on!(app, window, Session, on_disconnect, |app, w| disconnect(app, w));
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
    on!(app, window, Session, on_toggle_sound, |app, w| {
        app.change_settings(|s| s.audio_muted = !s.audio_muted);
        if let Some(media) = app.remote.media() {
            media.set_muted(app.settings().audio_muted);
        }
        show_switches(app, w);
    });
    on!(app, window, Session, on_toggle_cursor, |app, w| toggle_cursor(app, w));
    on!(app, window, Session, on_toggle_capture, |app, w| toggle_capture(app, w));
    on!(app, window, Session, on_toggle_fullscreen, |app, w| set_fullscreen(app, w, !w.window().is_fullscreen()));
    on!(app, window, Session, on_type_clipboard, |app, _w| type_clipboard(app));
    on!(app, window, Session, on_typed, |app, _w, text| {
        if let Some(media) = app.remote.media() {
            match text.strip_prefix(' ') {
                Some("\n") => media.press_together(&[0x0D]),
                Some(typed) => media.text(typed),
                // The space that is always there was erased.
                None => media.press_together(&[0x08]),
            }
        }
    });
    on!(app, window, Session, on_touch, |app, w, finger, x, y| {
        if let Some(media) = app.remote.media() {
            let finger = match finger {
                TouchPhase::Down => Finger::Down,
                TouchPhase::Moved => Finger::Moved,
                TouchPhase::Up => Finger::Up,
                TouchPhase::Lost => Finger::Lost,
            };
            let scale = w.window().scale_factor();
            for input in TOUCH.with_borrow_mut(|t| t.act(finger, (x, y), Instant::now())) {
                media.touch(input.scaled(scale));
            }
        }
    });
    on!(app, window, Session, on_arrange, |app, w, visible, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.room = visible.then_some([x, y, width, height]));
        arrange(app, w);
    });
    on!(app, window, Session, on_cover, |app, w, open, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.cover = open.then_some([x, y, width, height]));
        arrange(app, w);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_stay_neighbours_at_any_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let (bar, room) = (physical([0.0, 0.0, 801.0, 49.0], scale), physical([0.0, 49.0, 801.0, 500.0], scale));
            assert_eq!(bar.y + bar.height, room.y, "{scale}");
            assert_eq!(bar.width, room.width);
        }
    }
}
