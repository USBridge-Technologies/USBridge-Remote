//! Where the picture goes, and what lies over it.

use std::{cell::RefCell, sync::Arc};

use slint::ComponentHandle;
use usbridge_stream::video::{Hole, Rect};

use crate::{app::App, pages::{game, on}, ui::{AppWindow, Session}};

const MENU_RADIUS: f32 = 8.0;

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

pub fn arrange(app: &App, window: &AppWindow) {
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

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_arrange, |app, w, visible, x, y, width, height| {
        LAYOUT.with_borrow_mut(|l| l.room = visible.then_some([x, y, width, height]));
        arrange(app, w);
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
    fn neighbours_stay_neighbours_at_any_scale() {
        for scale in [1.0, 1.25, 1.5, 1.75] {
            let (bar, room) = (physical([0.0, 0.0, 801.0, 49.0], scale), physical([0.0, 49.0, 801.0, 500.0], scale));
            assert_eq!(bar.y + bar.height, room.y, "{scale}");
            assert_eq!(bar.width, room.width);
        }
    }
}
