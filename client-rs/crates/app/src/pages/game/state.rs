//! What the page keeps between two presses.

use std::{collections::BTreeSet, sync::Arc};

use slint::ComponentHandle;
use usbridge_core::game::{FILE, Layout, Library};

use super::{drawing::{layer, shown_control}, editor::show_draft, library::rows};
use crate::{app::{App, lock}, model, pages::session, platform, session::controls::Place, ui::{AppWindow, Game as Page, GameLooks}};

/// Layouts are made for a phone held sideways, this wide at least. In less
/// room controls shrink. The same as `GameLooks.roomy`.
const ROOMY: f32 = 760.0;

/// A layout being changed.
pub(super) struct Draft {
    pub(super) layout: Layout,
    /// To go back to.
    pub(super) before: Layout,
    pub(super) selected: Option<usize>,
    /// The layout to change next, once it is said what becomes of this one.
    pub(super) next: Option<String>,
}

impl Draft {
    pub(super) fn is_changed(&self) -> bool {
        self.layout != self.before
    }
}

#[derive(Default)]
pub struct Game {
    pub(super) library: Library,
    /// The machine it is for.
    pub(super) machine: String,
    pub(super) on: bool,
    /// Only the button of the menu is left.
    pub(super) folded: bool,
    /// The game whose variants the menu shows.
    pub(super) open: Option<String>,
    pub(super) draft: Option<Draft>,
    /// Where the controls are, in logical pixels of the window.
    pub(super) area: Option<[f32; 4]>,
    /// The fingers that came down in it.
    pub(super) fingers: BTreeSet<i32>,
}

impl Game {
    pub fn new(library: Library) -> Self {
        Self { library, ..Self::default() }
    }

    pub(super) fn layout(&self) -> Layout {
        self.library.active_for(&self.machine)
    }

    /// What lies over the picture now.
    pub(super) fn shown(&self) -> Layout {
        let mut layout = self.layout();
        if self.folded {
            layout = layout.folded();
        }
        let shrink = self.area.map_or(1.0, |[_, _, width, _]| (width / ROOMY).clamp(0.1, 1.0));
        for control in &mut layout.controls {
            for size in [&mut control.size, &mut control.w, &mut control.h] {
                *size *= shrink;
            }
        }
        if !platform::GAME_LAYER {
            // Parts of the video window are cut out for them, which stay.
            layout.controls.iter_mut().for_each(|c| c.floating = false);
        }
        layout
    }
}

/// Changes what is set, and shows it.
pub(super) fn set(app: &Arc<App>, window: &AppWindow, change: impl FnOnce(&mut Game)) {
    {
        let mut game = lock(&app.game);
        let before = game.library.clone();
        change(&mut game);
        if game.library != before {
            app.save(FILE, &game.library);
        }
    }
    show(app, window);
}

pub(super) fn show(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Page>();
    let game = lock(&app.game);
    let layout = game.layout();
    global.set_on(game.on);
    global.set_folded(game.folded);
    global.set_name(layout.name.as_str().into());
    global.set_own(!layout.is_preset());
    model::update(&global.get_rows(), rows(&game.library, &layout.id, game.open.as_deref()), |m| global.set_rows(m));
    show_draft(&game, window);
    let shown = game.shown();
    let on = game.on;
    drop(game);
    let strength = shown.opacity / window.global::<GameLooks>().get_usual();
    global.set_strength(strength);
    model::update(&global.get_controls(), shown.controls.iter().map(shown_control).collect(), |m| global.set_controls(m));
    app.controls.set_layout(shown);
    if !on && let Some(media) = app.remote.media() {
        media.unplug_pad(crate::session::pads::TOUCH);
    }
    lay(app, window);
}

pub fn is_on(app: &App) -> bool {
    lock(&app.game).on
}

/// Where a layer of the system has to draw the controls, and how they look.
pub fn wanted_layer(app: &App, window: &AppWindow) -> Option<([f32; 4], String)> {
    let game = lock(&app.game);
    Some((game.area?, layer(window, &game.shown())))
}

/// The look of a layer that only takes fingers.
pub fn no_controls(window: &AppWindow) -> String {
    layer(window, &Layout::default())
}

/// Puts the controls where the screen said, or takes them away.
fn lay(app: &Arc<App>, window: &AppWindow) {
    let area = {
        let game = lock(&app.game);
        game.area.filter(|_| game.on)
    };
    match area {
        Some([x, y, width, height]) => {
            let scale = window.window().scale_factor();
            app.controls.arrange(Place { x: x * scale, y: y * scale, scale }, (width, height));
        }
        None => app.controls.release(),
    }
    session::arrange(app, window);
    session::refresh_cursors(app, window);
}
