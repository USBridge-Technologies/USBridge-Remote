//! The screen of a connection to one machine.

use std::{cell::RefCell, sync::{Arc, atomic::Ordering}, time::{Duration, Instant}};

use slint::{ComponentHandle, ModelRc, SharedString};
use usbridge_core::{activity::{Category, Entry}, api::{ApiError, Capability}, benchmark::streamer_name, connection::{Route, SavedConnection}, gamestream::{self, Step}, settings::{Codec, Cursors, InputTool, KeepAlive, KeyboardMode, Nudge, StatsOverlay, Toolbar, VideoPreferences}};
use usbridge_stream::{next_frame, uplink::Takes, video::{Hole, Input, Rect}};

use super::{on, open_dialog};
use crate::{
    app::{App, lock},
    model,
    platform::{self, KeyGrab, MouseCapture, WindowEvent, wifi, window_handle},
    session::{self, ConnectError, News, Screen, Target, VirtualScreen, choices, clipboard::{self, Ask}, keyboard::{Hotkey, key_of}, media::Media, note, pads, touch::{Finger, Touch}, uplink, usb},
    ui::{self, AppWindow, BarTool, Dialog, Display, HeldKeys, Host, HostPage, KeyboardMode as Mode, Session, SessionMenu, SessionPhase, Shell, ToolChoice, ToolbarTools, TouchPhase},
};

/// The net graph's tick: a lost packet or a stalled frame shows as its own.
const STATS_INTERVAL: Duration = Duration::from_millis(100);
/// Ticks between updates of the frame rate on the bar.
const LABEL_TICKS: u32 = 10;
/// A still screen sends no frames.
const FRAME: Duration = Duration::from_millis(1500);
/// A click of the wheel is 60 logical pixels for the toolkit, 120 for a host.
const WHEEL: f32 = 2.0;
const MENU_RADIUS: f32 = 8.0;
/// How often it is seen to that the machine stays awake.
const WATCH: Duration = Duration::from_secs(5);
/// In seconds; the menu has these after "Off".
const IDLE: [u32; 5] = [30, 60, 120, 300, 600];
/// The sliders of the figures over the picture go in steps, from these on.
const NOTE_STEP: u32 = 5;
const NOTE_SMALLEST: u32 = 40;
const NOTE_LARGEST: u32 = 150;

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
    /// A menu, the one it opened, the keyboard, and a note.
    covers: [Option<[f32; 4]>; 4],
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

pub(super) fn arrange(app: &App, window: &AppWindow) {
    if let Some(media) = app.remote.media() {
        let scale = window.window().scale_factor();
        let Layout { room, covers } = LAYOUT.with_borrow(|l| *l);
        let covers = covers.into_iter().flatten().map(|c| (c, MENU_RADIUS)).chain(super::game::covers(app));
        let covers: Vec<_> = covers.map(|(area, radius)| Hole { area: physical(area, scale), radius: (radius * scale) as i32 }).collect();
        media.arrange(room.map(|r| physical(r, scale)), &covers, scale);
        // On Wayland the picture moves with the window's next one.
        #[cfg(target_os = "linux")]
        window.window().request_redraw();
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

fn show_switches(app: &App, window: &AppWindow) {
    let (global, settings) = (window.global::<Session>(), app.settings());
    global.set_muted(settings.audio_muted);
    global.set_cursors(match settings.cursors() {
        Cursors::Local => ui::Cursors::Local,
        Cursors::Remote => ui::Cursors::Remote,
        Cursors::Both => ui::Cursors::Both,
    });
    global.set_clipboard_sync(settings.clipboard_sync);
    global.set_wifi_streaming(settings.wifi_streaming);
    global.set_keyboard_mode(match settings.keyboard_mode {
        KeyboardMode::Keys => Mode::Keys,
        KeyboardMode::Characters => Mode::Characters,
        KeyboardMode::Clipboard => Mode::Clipboard,
    });
    global.set_can_capture(!cfg!(any(target_os = "android", target_os = "ios")));
    let KeepAlive { nudge, idle_seconds } = settings.keep_alive;
    global.set_keep_alive_shift(nudge == Nudge::Shift);
    global.set_keep_alive(IDLE.iter().position(|s| *s == idle_seconds).map_or(0, |i| i as i32 + 1));
    let StatsOverlay { shown, size, background } = settings.stats;
    global.set_note(shown);
    global.set_note_size(((size.max(NOTE_SMALLEST) - NOTE_SMALLEST) / NOTE_STEP) as i32);
    global.set_note_background((background / NOTE_STEP) as i32);
    global.set_tools(tools(&settings.toolbar));
    global.set_tools_preset(PRESETS.iter().position(|p| *p == settings.toolbar).map_or(-1, |i| i as i32));
    let (on, off) = settings.toolbar.inputs();
    let all: Vec<_> = on.iter().map(|t| (t, true)).chain(off.iter().map(|t| (t, false))).map(|(t, on)| ToolChoice { tool: shown_tool(*t), on }).collect();
    global.set_input_tools(all.as_slice().into());
    global.set_input_tools_on(on.len() as i32);
    show_bar(&settings.toolbar, window);
}

pub(super) fn show_bar(toolbar: &Toolbar, window: &AppWindow) {
    let global = window.global::<Session>();
    let (wifi, kvm) = (global.get_wifi(), window.global::<Host>().get_kvm());
    let shown = |roomy| bar(toolbar, wifi, kvm, roomy).into_iter().map(|(tool, line)| BarTool { tool: shown_tool(tool), line }).collect::<Vec<_>>().as_slice().into();
    global.set_bar(shown(true));
    global.set_narrow_bar(shown(false));
}

/// The tools of the bar, each with whether a line is before it.
fn bar(toolbar: &Toolbar, wifi: bool, kvm: bool, roomy: bool) -> Vec<(InputTool, bool)> {
    use InputTool::{Card, Clipboard, Keyboard, Layout, Mcp, Mouse, Network, Scripts, Wifi};
    // What the user's hands do, what the KVM has, and what works by itself.
    let kind = |tool| match tool {
        Network | Card => 1,
        Scripts | Mcp => 2,
        _ => 0,
    };
    let mut before = None;
    let fits = |tool: &InputTool| (wifi || *tool != Wifi) && (kvm || !matches!(tool, Network | Card | Scripts)) && (roomy || matches!(tool, Keyboard | Layout | Mouse | Clipboard | Mcp));
    toolbar.inputs().0.into_iter().filter(fits).map(|tool| {
        // Lines set the kinds apart.
        let line = before.replace(kind(tool)).is_some_and(|before| before != kind(tool));
        (tool, line)
    }).collect()
}

macro_rules! same_tools {
    ($($tool:ident)*) => {
        fn shown_tool(tool: InputTool) -> ui::InputTool {
            match tool { $(InputTool::$tool => ui::InputTool::$tool),* }
        }
        fn chosen_tool(tool: ui::InputTool) -> InputTool {
            match tool { $(ui::InputTool::$tool => InputTool::$tool),* }
        }
    };
}
same_tools!(Keyboard Layout Mouse Clipboard Screenshot Hotkeys KeepAlive Benchmark Wifi Network Card Scripts Mcp);

const PRESETS: [Toolbar; 3] = [Toolbar::MINIMAL, Toolbar::UNIVERSAL, Toolbar::EVERYTHING];

macro_rules! same_fields {
    ($($field:ident)*) => {
        fn tools(from: &Toolbar) -> ToolbarTools {
            ToolbarTools { $($field: from.$field),* }
        }
        fn choose_tools(from: &ToolbarTools, to: &mut Toolbar) {
            $(to.$field = from.$field;)*
        }
    };
}
same_fields!(video display rate size sound stats stats_settings fullscreen more route);

/// Changes a setting of the menus and shows it.
fn set(app: &App, window: &AppWindow, change: impl FnOnce(&mut usbridge_core::settings::Settings)) {
    app.change_settings(change);
    show_switches(app, window);
}

fn set_stats(app: &App, window: &AppWindow, change: impl FnOnce(&mut StatsOverlay)) {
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

pub(super) fn show(window: &AppWindow, phase: SessionPhase, status: impl Into<SharedString>) {
    let global = window.global::<Session>();
    global.set_phase(phase);
    global.set_status(status.into());
    global.set_pin(SharedString::default());
    global.set_menu(SessionMenu::None);
}

pub fn open(app: &Arc<App>, window: &AppWindow, connection: SavedConnection) {
    let global = window.global::<Session>();
    global.set_attempt(connection.name.as_str().into());
    global.set_attempt_error(SharedString::default());
    *lock(&app.opened) = Some(connection.clone());
    session::open(app, connection.clone(), |app, generation, result| {
        app.on_ui(move |app, window| {
            if !app.remote.is_current(generation) {
                return;
            }
            match result {
                Ok(target) => {
                    enter(app, window, &connection);
                    offer(app, window, &target, generation);
                    if let Some(agent) = target.agent.clone() {
                        super::machines::enroll(app, agent, connection);
                    }
                }
                Err(error) => {
                    tracing::warn!(target: "video", %error, "could not connect");
                    window.global::<Session>().set_attempt_error(advice(&error).into());
                }
            }
        });
    });
}

/// What went wrong, and what can be done about it.
fn advice(error: &ConnectError) -> String {
    match error {
        ConnectError::Agent(ApiError::Unreachable(_)) => "The machine does not answer. Check that it is switched on and that this device is in the same network, or connect through Tailscale.".into(),
        ConnectError::Agent(ApiError::Unauthorized) => "The machine does not accept the saved token. Copy the current one from the machine and enter it with Edit.".into(),
        ConnectError::NoAddress => "This connection has no address for the chosen route. Enter one with Edit.".into(),
        _ => error.to_string(),
    }
}

/// Gives up looking for a machine, or closes the news that it was not found.
fn cancel_attempt(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Session>();
    session::close(app);
    global.set_attempt(SharedString::default());
    global.set_attempt_error(SharedString::default());
}

/// From the pages of the window to the machine that was found.
fn enter(app: &Arc<App>, window: &AppWindow, connection: &SavedConnection) {
    let global = window.global::<Session>();
    global.set_attempt(SharedString::default());
    global.set_machine(connection.name.as_str().into());
    global.set_route(if connection.effective_route() == Route::Tailscale { "Tailscale" } else { "LAN" }.into());
    global.set_stats(SharedString::default());
    global.set_displays(ModelRc::default());
    show_switches(app, window);
    clipboard::stop(app);
    super::game::meet(app, window, connection);
    uplink::meet(app, connection);
    *lock(&app.draft) = None;
}

/// Asks how to stream, where there is a choice.
fn offer(app: &Arc<App>, window: &AppWindow, target: &Arc<Target>, generation: u64) {
    super::host::meet(app, window);
    let global = window.global::<Session>();
    let can = |capability| target.agent.as_ref().is_some_and(|a| a.can(capability));
    global.set_shares_clipboard(target.agent.is_some());
    global.set_can_virtual(target.info.as_ref().is_some_and(|i| i.virtual_display_supported) && can(Capability::Display));
    global.set_can_be_main(can(Capability::DisplayMain));
    global.set_can_be_only(can(Capability::DisplayExclusive));
    show_choices(app, window);
    global.set_refresh(choices::nearest(&choices::REFRESH_RATES, choices::REFRESH) as i32);
    // A benchmark has to end first; the window waits for that.
    if target.kvm && !super::benchmark::is_running(app) {
        app.remote.app.store(0, Ordering::Relaxed);
        return stream(app, window, Screen::Physical);
    }
    show(window, SessionPhase::Ready, "");
    open_dialog(window, Dialog::StartStream);
    show_apps(app, window, Vec::new());
    let (app, target) = (app.clone(), target.clone());
    app.runtime.clone().spawn(async move {
        let apps = session::apps(&app, &target).await;
        app.on_ui(move |app, window| {
            if !apps.is_empty() && app.remote.is_current(generation) {
                show_apps(app, window, apps);
            }
        });
    });
}

/// Selects the app chosen last, on any machine, while there is one.
fn show_apps(app: &App, window: &AppWindow, mut apps: Vec<gamestream::App>) {
    if apps.is_empty() {
        apps.push(gamestream::App { id: 0, title: "Desktop".into(), hdr: false });
    }
    let last = lock(&app.last_app).clone();
    let last = apps.iter().find(|a| Some(&a.title) == last.as_ref()).map(|a| a.id);
    let chosen = gamestream::pick(&apps, last).map_or(0, |a| a.id);
    let global = window.global::<Session>();
    global.set_apps(names(&apps, |a| a.title.clone()).as_slice().into());
    global.set_app(apps.iter().position(|a| a.id == chosen).unwrap_or(0) as i32);
    *lock(&app.apps) = apps;
}

/// The one to start, and to select the next time.
fn chosen_app(app: &App, window: &AppWindow) -> u32 {
    let index = window.global::<Session>().get_app();
    let Some(chosen) = usize::try_from(index).ok().and_then(|i| lock(&app.apps).get(i).cloned()) else { return 0 };
    *lock(&app.last_app) = Some(chosen.title);
    chosen.id
}

fn stream(app: &Arc<App>, window: &AppWindow, screen: Screen) {
    if super::benchmark::is_running(app) {
        return app.notify("A benchmark is running. Stop it first.");
    }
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

/// The virtual screen as last chosen.
fn virtual_screen(window: &AppWindow) -> Screen {
    let global = window.global::<Session>();
    Screen::Virtual(VirtualScreen {
        refresh: choices::REFRESH_RATES[(global.get_refresh().max(0) as usize).min(choices::REFRESH_RATES.len() - 1)],
        primary: global.get_can_be_main() && global.get_virtual_main(),
        exclusive: global.get_can_be_only() && global.get_virtual_only(),
    })
}

/// The screens for the menu in the bar.
fn ask_displays(app: &Arc<App>) {
    let Some(target) = app.remote.target() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let Some(agent) = &target.agent else { return };
        let (monitors, info) = tokio::join!(agent.monitors(), agent.video_info());
        app.on_ui(move |app, window| match (monitors, info) {
            (Ok(monitors), Ok(info)) => {
                let global = window.global::<Session>();
                let video = app.settings().video;
                let offered = global.get_can_virtual().then_some((video.width, video.height, video.fps));
                let displays = choices::displays(&monitors, offered).into_iter().map(|(id, name)| Display { id: id.into(), name: name.into() });
                global.set_display(info.device.into());
                global.set_displays(displays.collect::<Vec<_>>().as_slice().into());
            }
            (Err(error), _) | (_, Err(error)) => {
                window.global::<Session>().set_menu(SessionMenu::None);
                app.notify(error.to_string());
            }
        });
    });
}

fn choose_display(app: &Arc<App>, window: &AppWindow, id: String) {
    // It would change the screen under a measurement.
    if super::benchmark::is_running(app) || id.is_empty() {
        return stream(app, window, virtual_screen(window));
    }
    let Some(target) = app.remote.target() else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let Some(agent) = &target.agent else { return };
        match agent.select_monitor(&id).await {
            Ok(()) => app.on_ui(start_over),
            Err(error) => app.notify(error.to_string()),
        }
    });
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
        release_keys(app, window);
    }
}

/// The keyboard on the screen shows what is held on the machine.
fn show_held(window: &AppWindow, media: Option<&Media>) {
    let global = window.global::<Session>();
    let held = media.map(Media::held).unwrap_or_default();
    global.set_held(HeldKeys { shift: held.shift, control: held.control, alt: held.alt, win: held.win, caps: global.get_held().caps });
}

fn release_keys(app: &App, window: &AppWindow) {
    let media = app.remote.media();
    if let Some(media) = &media {
        media.release_keys();
    }
    show_held(window, media.as_deref());
}

/// A key of the keyboard on the screen.
fn press_key(app: &App, window: &AppWindow, key: i32, pressed: bool) {
    const CAPS_LOCK: u8 = 0x14;
    let (Some(media), Ok(key)) = (app.remote.media(), u8::try_from(key)) else { return };
    media.press(key, pressed);
    show_held(window, Some(&media));
    if key == CAPS_LOCK && pressed {
        // Nobody says whether it is on there; this is what was done here.
        let global = window.global::<Session>();
        let held = global.get_held();
        global.set_held(HeldKeys { caps: !held.caps, ..held });
    }
}

/// Tells both ends how text is entered.
fn apply_keyboard_mode(app: &Arc<App>) {
    let mode = app.settings().keyboard_mode;
    if let Some(media) = app.remote.media() {
        media.release_keys();
        media.set_keyboard(|k| k.characters = mode != KeyboardMode::Keys);
    }
    let Some(target) = app.remote.target() else { return };
    app.runtime.spawn(async move {
        let Some(agent) = &target.agent else { return };
        // A KVM and older agents have only one way.
        if let Err(error) = agent.paste_text(mode == KeyboardMode::Clipboard).await {
            tracing::debug!(target: "input", %error, "the way text is entered was not changed");
        }
    });
}

fn choose_keyboard_mode(app: &Arc<App>, window: &AppWindow, mode: Mode) {
    let mode = match mode {
        Mode::Keys => KeyboardMode::Keys,
        Mode::Characters => KeyboardMode::Characters,
        Mode::Clipboard => KeyboardMode::Clipboard,
    };
    set(app, window, |s| s.keyboard_mode = mode);
    apply_keyboard_mode(app);
    show_held(window, app.remote.media().as_deref());
}

fn png(frame: &usbridge_stream::Sample) -> Result<Vec<u8>, png::EncodingError> {
    // What is behind the picture is of no interest.
    let pixels: Vec<u8> = frame.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, frame.width as u32, frame.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(file)
}

fn take_screenshot(app: &Arc<App>) {
    let Some(media) = app.remote.media() else { return };
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let frame = next_frame(FRAME).or_else(|| {
            // Something has to move there.
            app.runtime.block_on(media.nudge(Nudge::Mouse));
            next_frame(FRAME)
        });
        drop(media);
        match frame.map(|f| png(&f)) {
            Some(Ok(file)) => super::export(&app, "usbridge-screenshot", "png", file),
            Some(Err(error)) => app.notify(format!("Could not save: {error}")),
            None => app.notify("The machine sent no picture."),
        }
    });
}

fn ask_wifi(app: &Arc<App>) {
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let found = wifi::look();
        app.on_ui(move |app, window| {
            let global = window.global::<Session>();
            global.set_wifi(found.present);
            show_bar(&app.settings().toolbar, window);
            global.set_wifi_driver(found.driver_quiet.is_some());
            global.set_wifi_driver_quiet(found.driver_quiet == Some(true));
            global.set_wifi_needs_grant(found.needs_grant);
        });
    });
}

/// Keeps the Wi-Fi of this computer on its channel, or lets go of it.
fn hold_wifi(app: &Arc<App>, streams: bool) {
    hold_wifi_asking(app, streams, false);
}

/// `ask`: the user turned it on, and may be asked for a password.
fn hold_wifi_asking(app: &Arc<App>, streams: bool, ask: bool) {
    let wanted = streams && app.settings().wifi_streaming;
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        if ask && let Err(error) = wifi::allow() {
            app.notify(error);
        }
        let held = {
            let mut held = lock(&app.wifi);
            if !wanted {
                *held = None;
            } else if held.is_none() {
                *held = wifi::Quiet::start();
            }
            held.is_some()
        };
        app.on_ui(move |app, window| {
            window.global::<Session>().set_wifi_held(held);
            if ask {
                ask_wifi(app);
            }
        });
    });
}

fn toggle_wifi_driver(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Session>();
    let quiet = !global.get_wifi_driver_quiet();
    global.set_wifi_busy(true);
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        if let Err(error) = wifi::quiet_driver(quiet) {
            app.notify(error);
        }
        app.on_ui(|app, window| {
            window.global::<Session>().set_wifi_busy(false);
            ask_wifi(app);
        });
    });
}

/// Comes from any thread.
pub(super) fn report(app: &Arc<App>, generation: u64, news: News) {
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
            // One entry is enough for all streams of a benchmark.
            if !super::benchmark::is_running(app) {
                app.record(Entry::user(Category::Connection, "Connected", window.global::<Session>().get_machine().as_str()));
            }
            set_fullscreen(app, window, window.window().is_fullscreen());
            if let Some(media) = app.remote.media() {
                window.global::<Session>().set_pointer_here(!media.takes_pointer());
                // A streamer without an agent keeps its own until asked.
                let told = app.remote.target().is_some_and(|t| t.agent.is_some());
                show_cursors(app, window, &media, told);
            }
            measure(app, generation);
            keep_awake(app, generation);
            apply_keyboard_mode(app);
            show_held(window, None);
            clipboard::start(app);
            uplink::resume(app);
            pads::resume(app);
            hold_wifi(app, true);
        }
        News::Ended => stopped(app, window, "The machine ended the stream."),
        News::Failed(reason) => stopped(app, window, reason),
        News::Touched => window.global::<Session>().set_menu(SessionMenu::None),
    }
}

fn stopped(app: &Arc<App>, window: &AppWindow, reason: impl Into<SharedString>) {
    leave_modes(app, window);
    clipboard::stop(app);
    uplink::stop(app);
    pads::stop(app);
    hold_wifi(app, false);
    session::halt(app);
    window.global::<Session>().set_stats(SharedString::default());
    show(window, SessionPhase::Failed, reason);
}

fn measure(app: &Arc<App>, generation: u64) {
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
            tokio::time::sleep(STATS_INTERVAL).await;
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

fn keep_awake(app: &Arc<App>, generation: u64) {
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        loop {
            tokio::time::sleep(WATCH).await;
            let Some(media) = app.remote.media().filter(|_| app.remote.is_current(generation)) else { return };
            if let Some(wifi) = &mut *lock(&app.wifi) {
                wifi.refresh();
            }
            let KeepAlive { nudge, idle_seconds } = app.settings().keep_alive;
            if idle_seconds > 0 && media.idle() >= Duration::from_secs(idle_seconds.into()) {
                media.nudge(nudge).await;
            }
        }
    });
}

fn disconnect(app: &Arc<App>, window: &AppWindow) {
    super::benchmark::leave(app);
    leave_modes(app, window);
    super::close_dialog(window);
    let global = window.global::<Session>();
    if global.get_phase() == SessionPhase::Live {
        app.record(Entry::user(Category::Connection, "Disconnected", global.get_machine().as_str()));
    }
    super::host::leave(app, window);
    usb::stop(app);
    clipboard::stop(app);
    uplink::stop(app);
    pads::stop(app);
    hold_wifi(app, false);
    global.set_keyboard(false);
    session::close(app);
    show(window, SessionPhase::Closed, "");
}

fn leave_modes(app: &Arc<App>, window: &AppWindow) {
    release_mouse(app, window);
    super::game::leave(app, window);
    set_fullscreen(app, window, false);
}

/// The cursors over the picture, as chosen and as the mouse is used now.
fn show_cursors(app: &App, window: &AppWindow, media: &Media, remote_too: bool) {
    let captured = HOOKS.with_borrow(|h| h.mouse.is_some());
    let (local, remote) = app.settings().cursors().shown(media.is_kvm(), captured);
    media.show_local_cursor(local);
    window.global::<Session>().set_pointer_hidden(!local);
    if remote_too {
        media.show_remote_cursor(remote);
    }
}

pub(super) fn release_mouse(app: &App, window: &AppWindow) {
    if HOOKS.with_borrow_mut(|h| h.mouse.take()).is_some() {
        window.global::<Session>().set_mouse_captured(false);
        if let Some(media) = app.remote.media() {
            media.set_relative(false);
            show_cursors(app, window, &media, true);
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
    HOOKS.with_borrow_mut(|h| h.mouse = capture);
    show_cursors(app, window, &media, true);
    window.global::<Session>().set_mouse_captured(true);
    app.notify("Mouse captured. Ctrl+Alt+Shift+Z releases it.");
}

pub(super) fn set_fullscreen(app: &App, window: &AppWindow, on: bool) {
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
                let Some(media) = media.upgrade().filter(|m| m.grabs(key)) else { return false };
                if let (Some(hotkey), Some(app)) = (media.key(key, pressed), app.upgrade()) {
                    app.on_ui(move |app, window| act(app, window, hotkey));
                }
                true
            })
        }
        _ => None,
    };
    HOOKS.with_borrow_mut(|h| h.keys = grab);
}

#[cfg(target_os = "linux")]
fn follow_focus(focused: bool) {
    HOOKS.with_borrow(|h| {
        if let Some(keys) = &h.keys {
            keys.follow_focus(focused);
        }
    });
}

fn act(app: &Arc<App>, window: &AppWindow, hotkey: Hotkey) {
    // It has let go of the others.
    show_held(window, None);
    match hotkey {
        Hotkey::Quit => disconnect(app, window),
        Hotkey::Fullscreen => set_fullscreen(app, window, !window.window().is_fullscreen()),
        Hotkey::LeaveFullscreen => set_fullscreen(app, window, false),
        Hotkey::MouseMode => toggle_capture(app, window),
        Hotkey::ReleaseMouse => release_mouse(app, window),
        Hotkey::Cursor => next_cursors(app, window),
        Hotkey::TypeClipboard => type_clipboard(app),
        Hotkey::Stats => set_stats(app, window, |s| s.shown = !s.shown),
        Hotkey::Microphone => toggle_microphone(app, window),
    }
}

fn toggle_microphone(app: &Arc<App>, window: &AppWindow) {
    let here = uplink::here(app);
    if !here.supported.contains(Takes::MICROPHONE) {
        return app.notify("The microphone of this system cannot be sent yet.");
    }
    if here.profile.is_none() {
        return app.notify("The machine has not said yet what it can take. Try again in a moment.");
    }
    // Off is always possible.
    let refusal = here.refusal(Takes::MICROPHONE, window.global::<Host>().get_kvm()).filter(|_| !here.on.contains(uplink::MICROPHONE));
    app.notify(match refusal {
        Some(reason) => reason,
        None if uplink::toggle(app, uplink::MICROPHONE) => "The microphone is on: the machine hears you.",
        None => "The microphone is off.",
    });
}

fn choose_cursors(app: &App, window: &AppWindow, cursors: Cursors) {
    app.change_settings(|s| s.set_cursors(cursors));
    show_switches(app, window);
    if let Some(media) = app.remote.media() {
        show_cursors(app, window, &media, true);
    }
}

fn next_cursors(app: &Arc<App>, window: &AppWindow) {
    let Some(media) = app.remote.media() else { return };
    if HOOKS.with_borrow(|h| h.mouse.is_some()) {
        return app.notify("A captured mouse has only the machine's cursor.");
    }
    let now = app.settings().cursors();
    let next = if window.global::<Session>().get_can_capture() {
        now.next(media.is_kvm())
    } else if now == Cursors::Local {
        // A phone has none of its own.
        Cursors::Both
    } else {
        Cursors::Local
    };
    choose_cursors(app, window, next);
    app.notify(match next {
        Cursors::Local => "This computer's cursor is shown.",
        Cursors::Remote => "The machine's cursor is shown.",
        Cursors::Both => "Both cursors are shown.",
    });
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
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    if let WindowEvent::Placed | WindowEvent::Closing = event {
        platform::placement::changed(app, window, matches!(event, WindowEvent::Closing));
        // They are gone with the window, and what is on it has to go before.
        #[cfg(target_os = "linux")]
        if let WindowEvent::Closing = event {
            HOOKS.take();
            if let Some(media) = app.remote.media() {
                media.arrange(None, &[], window.window().scale_factor());
            }
            session::halt(app);
        }
        return false;
    }
    let Some(media) = app.remote.media() else { return false };
    match event {
        WindowEvent::Key { key, text, pressed } => {
            let busy = window.global::<Shell>().get_dialog() != Dialog::None || window.global::<Session>().get_menu() != SessionMenu::None || window.global::<Host>().get_page() != HostPage::Control;
            if busy && pressed {
                return false;
            }
            if pressed && text.is_some_and(|text| media.types(&text)) {
                return true;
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
            show_held(window, None);
            release_mouse(app, window);
            #[cfg(target_os = "linux")]
            follow_focus(false);
        }
        #[cfg(target_os = "linux")]
        WindowEvent::FocusGained => follow_focus(true),
        // After the toolkit has taken the new scale over.
        WindowEvent::Rescaled => app.on_ui(|app, window| arrange(app, window)),
        #[cfg(not(target_os = "android"))]
        WindowEvent::Touch { finger, phase, at } => {
            let scale = window.window().scale_factor();
            return super::game::touched(app, window, finger, phase, (at.0 / scale, at.1 / scale));
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        WindowEvent::Placed | WindowEvent::Closing => {}
    }
    false
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    show_switches(app, window);
    ask_wifi(app);
    let (this, weak) = (app.clone(), window.as_weak());
    platform::on_window_event(window, move |event| weak.upgrade().is_some_and(|window| on_window_event(&this, &window, event)));

    on!(app, window, Session, on_start, |app, w, made| {
        let (screen, id) = if made { (virtual_screen(w), 0) } else { (Screen::Physical, chosen_app(app, w)) };
        app.remote.app.store(id, Ordering::Relaxed);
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
    on!(app, window, Session, on_ask_displays, |app, _w| ask_displays(app));
    on!(app, window, Session, on_choose_display, |app, w, id| choose_display(app, w, id.into()));
    on!(app, window, Session, on_cancel_attempt, |app, w| cancel_attempt(app, w));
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
    on!(app, window, Session, on_choose_cursors, |app, w, cursors| choose_cursors(app, w, match cursors {
        ui::Cursors::Local => Cursors::Local,
        ui::Cursors::Remote => Cursors::Remote,
        ui::Cursors::Both => Cursors::Both,
    }));
    on!(app, window, Session, on_toggle_capture, |app, w| toggle_capture(app, w));
    on!(app, window, Session, on_toggle_fullscreen, |app, w| set_fullscreen(app, w, !w.window().is_fullscreen()));
    on!(app, window, Session, on_type_clipboard, |app, _w| type_clipboard(app));
    on!(app, window, Session, on_send_clipboard, |app, _w| clipboard::ask(app, Ask::Send));
    on!(app, window, Session, on_get_clipboard, |app, _w| clipboard::ask(app, Ask::Get));
    on!(app, window, Session, on_toggle_clipboard_sync, |app, w| set(app, w, |s| s.clipboard_sync = !s.clipboard_sync));
    on!(app, window, Session, on_choose_keyboard_mode, |app, w, mode| choose_keyboard_mode(app, w, mode));
    on!(app, window, Session, on_take_screenshot, |app, _w| take_screenshot(app));
    on!(app, window, Session, on_ask_wifi, |app, _w| ask_wifi(app));
    on!(app, window, Session, on_toggle_wifi_streaming, |app, w| {
        let global = w.global::<Session>();
        // On, but not allowed yet: a click asks again rather than turning it off.
        let grant = app.settings().wifi_streaming && global.get_wifi_needs_grant();
        if !grant {
            set(app, w, |s| s.wifi_streaming = !s.wifi_streaming);
        }
        let on = app.settings().wifi_streaming;
        hold_wifi_asking(app, global.get_phase() == SessionPhase::Live, on);
    });
    on!(app, window, Session, on_toggle_wifi_driver, |app, w| toggle_wifi_driver(app, w));
    on!(app, window, Session, on_press_key, |app, w, key, pressed| press_key(app, w, key, pressed));
    on!(app, window, Session, on_release_keys, |app, w| release_keys(app, w));
    on!(app, window, Session, on_typed, |app, _w, text| {
        if let Some(media) = app.remote.media() {
            match text.strip_prefix(' ') {
                Some("\n") => media.press_together(&[0x0D]),
                Some(typed) => {
                    // With Ctrl held a letter is a shortcut, not a text.
                    let key = typed.chars().next().and_then(key_of).filter(|_| media.held() != Default::default());
                    match key {
                        Some(key) => {
                            media.press(key, true);
                            media.press(key, false);
                        }
                        None => media.text(typed),
                    }
                }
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
    on!(app, window, Session, on_point, |app, w, phase, button, x, y| {
        if let Some(media) = app.remote.media() {
            let scale = w.window().scale_factor();
            let (x, y) = ((x * scale).round() as i32, (y * scale).round() as i32);
            media.pointer(match phase {
                TouchPhase::Down => Input::Pressed { x, y, button },
                TouchPhase::Moved => Input::Moved { x, y },
                TouchPhase::Up | TouchPhase::Lost => Input::Released { x, y, button },
            });
        }
    });
    on!(app, window, Session, on_wheel, |app, _w, right, up| {
        if let Some(media) = app.remote.media() {
            media.wheel((up * WHEEL).round() as i32, (right * WHEEL).round() as i32);
        }
    });
    on!(app, window, Session, on_arrange, |app, w, visible, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.room = visible.then_some([x, y, width, height]));
        arrange(app, w);
    });
    on!(app, window, Session, on_choose_keep_alive, |app, w, choice| {
        let chosen = usize::try_from(choice - 1).ok().and_then(|i| IDLE.get(i)).copied().unwrap_or_default();
        // The same once more turns it off.
        set(app, w, |s| s.keep_alive.idle_seconds = if s.keep_alive.idle_seconds == chosen { 0 } else { chosen });
    });
    on!(app, window, Session, on_choose_nudge, |app, w, shift| {
        set(app, w, |s| {
            s.keep_alive.nudge = if shift { Nudge::Shift } else { Nudge::Mouse };
            if s.keep_alive.idle_seconds == 0 {
                s.keep_alive.idle_seconds = IDLE[0];
            }
        });
    });
    on!(app, window, Session, on_toggle_note, |app, w| set_stats(app, w, |s| s.shown = !s.shown));
    on!(app, window, Session, on_size_note, |app, w, step| set_stats(app, w, |s| s.size = (NOTE_SMALLEST + step.max(0) as u32 * NOTE_STEP).min(NOTE_LARGEST)));
    on!(app, window, Session, on_shade_note, |app, w, step| set_stats(app, w, |s| s.background = (step.max(0) as u32 * NOTE_STEP).min(100)));
    on!(app, window, Session, on_choose_tools, |app, w, chosen| set(app, w, |s| choose_tools(&chosen, &mut s.toolbar)));
    on!(app, window, Session, on_switch_tool, |app, w, tool, on| set(app, w, |s| s.toolbar.switch(chosen_tool(tool), on)));
    on!(app, window, Session, on_move_tool, |app, w, from, to| {
        if let (Ok(from), Ok(to)) = (from.try_into(), to.try_into()) {
            set(app, w, |s| s.toolbar.shift(from, to));
        }
    });
    on!(app, window, Session, on_choose_preset, |app, w, preset| {
        if let Some(chosen) = usize::try_from(preset).ok().and_then(|i| PRESETS.get(i)) {
            set(app, w, |s| s.toolbar = *chosen);
        }
    });
    on!(app, window, Session, on_cover, |app, w, cover, open, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.covers[cover.clamp(0, 3) as usize] = open.then_some([x, y, width, height]));
        arrange(app, w);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_set_apart_has_lines_on_both_sides() {
        let lines = |bar: Vec<(InputTool, bool)>| bar.into_iter().filter(|(_, line)| *line).map(|(tool, _)| tool).collect::<Vec<_>>();
        let mut toolbar = Toolbar::UNIVERSAL;
        assert_eq!(lines(bar(&toolbar, true, true, true)), [InputTool::Network, InputTool::Scripts], "scripts are beside MCP");
        assert_eq!(lines(bar(&toolbar, true, false, true)), [InputTool::Mcp]);
        toolbar.shift(9, 1);
        assert_eq!(lines(bar(&toolbar, true, false, true)), [InputTool::Mcp, InputTool::Layout]);
        toolbar.shift(1, 0);
        assert_eq!(lines(bar(&toolbar, true, false, true)), [InputTool::Keyboard]);
        assert_eq!(bar(&toolbar, false, true, false).len(), 5);
        assert!(bar(&toolbar, false, false, true).iter().all(|(tool, _)| !matches!(tool, InputTool::Wifi | InputTool::Network | InputTool::Card | InputTool::Scripts)));
    }

    #[test]
    fn a_screenshot_has_the_colours_of_the_frame() {
        let frame = usbridge_stream::Sample { pixels: vec![1, 2, 3, 0, 4, 5, 6, 0], width: 2, height: 1 };
        let file = png(&frame).unwrap();
        let mut reader = png::Decoder::new(file.as_slice()).read_info().unwrap();
        let mut pixels = vec![0; 6];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn neighbours_stay_neighbours_at_any_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let (bar, room) = (physical([0.0, 0.0, 801.0, 49.0], scale), physical([0.0, 49.0, 801.0, 500.0], scale));
            assert_eq!(bar.y + bar.height, room.y, "{scale}");
            assert_eq!(bar.width, room.width);
        }
    }
}
