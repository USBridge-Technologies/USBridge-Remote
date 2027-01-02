//! Where the picture goes, and what lies over it.

use std::{cell::{Cell, RefCell}, sync::Arc, time::Duration};

use slint::{ComponentHandle, Timer, TimerMode};
use usbridge_stream::video::{Hole, Rect};

use crate::{app::App, pages::{game, on, touch_layer}, ui::{AppWindow, Session}};

/// `Size.radius-lg`, which menus, the keyboard and notes have.
const MENU_RADIUS: f32 = 12.0;
/// Which of the covers is a note.
const NOTE: usize = 3;

/// Where video goes, as the screen last said, in logical pixels.
#[derive(Default, Clone, Copy)]
struct Layout {
    room: Option<[f32; 4]>,
    /// A menu, the one it opened, the keyboard, and a note.
    covers: [Option<[f32; 4]>; 4],
}

thread_local! {
    static LAYOUT: RefCell<Layout> = RefCell::default();
    /// Where the picture was put last, and where it is to go once that is settled.
    static PLACED: Cell<Option<Rect>> = const { Cell::new(None) };
    static WANTED: Cell<Option<Rect>> = const { Cell::new(None) };
    static SETTLING: Timer = Timer::default();
    static REDRAWS: [Timer; 3] = Default::default();
}

/// Android makes new buffers for every size of the picture's surface, and until
/// one is drawn stretches the old. A keyboard that comes changes the size more
/// than once; it covers the picture meanwhile.
const SETTLED: Duration = Duration::from_millis(150);
/// The surface gets its size some time after it was asked for, and nothing is
/// drawn then while the picture stands still. The first may only make the
/// buffers that the next one draws to.
const REDRAWN: [Duration; 3] = [Duration::from_millis(40), Duration::from_millis(100), Duration::from_millis(250)];

/// Whether only the room below the picture becomes more or less.
fn only_lower(from: Option<Rect>, to: Option<Rect>) -> bool {
    matches!((from, to), (Some(a), Some(b)) if (a.x, a.y, a.width) == (b.x, b.y, b.width) && a.height != b.height)
}

fn physical([x, y, width, height]: [f32; 4], scale: f32) -> Rect {
    let edge = |v: f32| (v * scale).round() as i32;
    // From edges, so neighbours neither overlap nor leave a gap.
    Rect { x: edge(x), y: edge(y), width: edge(x + width) - edge(x), height: edge(y + height) - edge(y) }
}

/// Where fingers move the cursor: over the picture, unless something lies
/// there that they are to reach. A note goes by itself.
pub fn touch_room(app: &App) -> Option<[f32; 4]> {
    let Layout { room, covers } = LAYOUT.with_borrow(|l| *l);
    room.filter(|_| covers[..NOTE].iter().all(Option::is_none) && app.remote.media().is_some_and(|m| m.zooms()))
}

/// In logical pixels of the window.
pub(super) fn room_corner() -> (f32, f32) {
    LAYOUT.with_borrow(|l| l.room).map_or((0.0, 0.0), |[x, y, ..]| (x, y))
}

pub fn arrange(app: &Arc<App>, window: &AppWindow) {
    touch_layer::lay(app, window);
    if !cfg!(target_os = "android") {
        return put(app, window);
    }
    let scale = window.window().scale_factor();
    let wanted = LAYOUT.with_borrow(|l| l.room).map(|r| physical(r, scale));
    if WANTED.replace(wanted) != wanted {
        if app.remote.media().is_some() && only_lower(PLACED.get(), wanted) {
            SETTLING.with(|timer| later(app, window, timer, SETTLED, place));
        } else {
            SETTLING.with(Timer::stop);
            place(app, window);
        }
    } else if PLACED.get() == wanted {
        put(app, window);
    }
}

fn later(app: &Arc<App>, window: &AppWindow, timer: &Timer, after: Duration, act: fn(&Arc<App>, &AppWindow)) {
    let (app, window) = (Arc::downgrade(app), window.as_weak());
    timer.start(TimerMode::SingleShot, after, move || {
        if let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) {
            act(&app, &window);
        }
    });
}

fn place(app: &Arc<App>, window: &AppWindow) {
    PLACED.set(WANTED.get());
    put(app, window);
    REDRAWS.with(|timers| timers.iter().zip(REDRAWN).for_each(|(timer, after)| later(app, window, timer, after, put)));
}

fn put(app: &Arc<App>, window: &AppWindow) {
    if let Some(media) = app.remote.media() {
        let scale = window.window().scale_factor();
        let Layout { room, covers } = LAYOUT.with_borrow(|l| *l);
        let covers = covers.into_iter().flatten().map(|c| (c, MENU_RADIUS)).chain(game::covers(app));
        let covers: Vec<_> = covers.map(|(area, radius)| Hole { area: physical(area, scale), radius: (radius * scale) as i32 }).collect();
        media.arrange(room.map(|r| physical(r, scale)), &covers, scale);
        // On Wayland the picture moves with the window's next one.
        #[cfg(target_os = "linux")]
        window.window().request_redraw();
    }
}

/// The screen is gone and says nothing more. What was laid over the picture
/// would stay, and take every finger.
pub(super) fn leave(app: &Arc<App>, window: &AppWindow) {
    LAYOUT.take();
    PLACED.set(None);
    WANTED.set(None);
    touch_layer::lay(app, window);
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_arrange, |app, w, visible, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.room = visible.then_some([x, y, width, height]));
        arrange(app, w);
    });
    on!(app, window, Session, on_cover, |app, w, cover, open, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.covers[cover.clamp(0, NOTE as i32) as usize] = open.then_some([x, y, width, height]));
        arrange(app, w);
    });
}

#[cfg(test)]
mod tests {
    use usbridge_core::{logs::LogBuffer, storage::Storage};

    use super::*;

    #[test]
    fn nothing_is_left_of_a_session_that_ended() {
        i_slint_backend_testing::init_no_event_loop();
        usbridge_core::init_tls();
        let data = tempfile::tempdir().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let window = AppWindow::new().unwrap();
        let _app = App::new(Storage::open(data.path()).unwrap(), LogBuffer::default(), runtime.handle().clone(), &window);
        let session = window.global::<Session>();
        session.invoke_arrange(true, 0.0, 49.0, 390.0, 700.0);
        session.invoke_cover(0, true, 10.0, 60.0, 100.0, 100.0);
        assert_eq!(room_corner(), (0.0, 49.0));
        session.invoke_disconnect();
        let Layout { room, covers } = LAYOUT.with_borrow(|l| *l);
        assert!(room.is_none() && covers.iter().all(Option::is_none));
    }

    #[test]
    fn a_keyboard_only_takes_room_below() {
        let room = |x, y, width, height| Some(Rect { x, y, width, height });
        let before = room(0, 254, 1080, 1870);
        assert!(only_lower(before, room(0, 254, 1080, 880)) && only_lower(room(0, 254, 1080, 880), before));
        for other in [before, None, room(110, 254, 1080, 880), room(0, 132, 2412, 780)] {
            assert!(!only_lower(before, other), "{other:?}");
        }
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
