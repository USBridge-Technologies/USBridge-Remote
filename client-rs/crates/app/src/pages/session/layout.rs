//! Where the picture goes, and what lies over it.

use std::{cell::RefCell, sync::Arc};

use slint::ComponentHandle;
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
    fn neighbours_stay_neighbours_at_any_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let (bar, room) = (physical([0.0, 0.0, 801.0, 49.0], scale), physical([0.0, 49.0, 801.0, 500.0], scale));
            assert_eq!(bar.y + bar.height, room.y, "{scale}");
            assert_eq!(bar.width, room.width);
        }
    }
}
