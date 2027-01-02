//! Changes a layout, and saves it or not.

use std::sync::Arc;

use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer};
use usbridge_core::game::{Kind, Layout, keys};
use usbridge_stream::next_frame;

use super::{drawing::shown_control, item::{FAINTEST, FREE, OPACITY_STEP, added, change, item, mappings, names, steps, switch_key}, library::switch, state::{Draft, Game, set, show}};
use crate::{app::{App, lock}, model, pages::on, platform, ui::{AppWindow, Game as Page, GameKey}};

/// What the editor dims has to be there soon.
const BACKDROP: std::time::Duration = std::time::Duration::from_millis(400);

pub(super) fn show_draft(game: &Game, window: &AppWindow) {
    let global = window.global::<Page>();
    global.set_editing(game.draft.is_some());
    let Some(draft) = &game.draft else { return };
    let layout = &draft.layout;
    model::update(&global.get_board(), layout.controls.iter().map(shown_control).collect(), |m| global.set_board(m));
    global.set_board_opacity(steps(layout.opacity * 100.0, FAINTEST, OPACITY_STEP));
    global.set_board_free(FREE.iter().position(|m| *m == layout.free.mode).unwrap_or(0) as i32);
    global.set_board_highlight(!layout.quiet);
    global.set_board_name(layout.name.as_str().into());
    global.set_asks(draft.next.is_some());
    let selected = draft.selected.and_then(|i| layout.controls.get(i));
    global.set_selected(draft.selected.map_or(-1, |i| i as i32));
    global.set_item(selected.map(item).unwrap_or_default());
    model::update(&global.get_mappings(), selected.map(|c| mappings(c.kind)).unwrap_or_default(), |m| global.set_mappings(m));
    let bind = selected.map(|c| c.bind.as_slice()).unwrap_or_default();
    let keys = if selected.is_some_and(|c| c.kind == Kind::Button) { keys::names() } else { Vec::new() };
    model::update(&global.get_keys(), keys.into_iter().map(|name| GameKey { on: bind.contains(&name), name: name.into() }).collect(), |m| global.set_keys(m));
}

fn edit(app: &Arc<App>, window: &AppWindow) {
    if platform::HANDHELD {
        crate::pages::session::set_fullscreen(app, window, true);
    }
    begin(app, window, None);
    let app = app.clone();
    app.runtime.clone().spawn_blocking(move || {
        let Some(frame) = next_frame(BACKDROP) else { return };
        let pixels: Vec<u8> = frame.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        let picture = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&pixels, frame.width as u32, frame.height as u32);
        app.on_ui(move |app, window| {
            if lock(&app.game).draft.is_some() {
                window.global::<Page>().set_backdrop(Image::from_rgb8(picture));
            }
        });
    });
}

/// Starts to change a layout, the one in use without an id.
fn begin(app: &Arc<App>, window: &AppWindow, id: Option<&str>) {
    {
        let game = lock(&app.game);
        let (all, global) = (game.library.all(), window.global::<Page>());
        let id = id.map_or_else(|| game.layout().id, Into::into);
        global.set_layout(all.iter().position(|l| l.id == id).map_or(-1, |i| i as i32));
        model::update(&global.get_layouts(), names(all.iter().map(|l| l.name.as_str())), |m| global.set_layouts(m));
    }
    set(app, window, |game| {
        let mut layout = id.and_then(|id| game.library.find(id)).unwrap_or_else(|| game.layout());
        if layout.is_preset() {
            // It is saved as a copy.
            layout.name += " *";
        }
        game.draft = Some(Draft { before: layout.clone(), layout, selected: None, next: None });
    });
}

fn named(mut layout: Layout) -> Layout {
    if layout.name.trim().is_empty() {
        layout.name = "Layout".into();
    }
    layout
}

fn finish(app: &Arc<App>, window: &AppWindow, save: bool) {
    let draft = lock(&app.game).draft.take();
    if let Some(draft) = draft.filter(|_| save) {
        set(app, window, |game| {
            let id = game.library.save(named(draft.layout));
            let machine = game.machine.clone();
            game.library.active.insert(machine, id);
        });
        switch(app, window, true);
    } else {
        let on = lock(&app.game).on;
        show(app, window);
        if platform::HANDHELD {
            crate::pages::session::set_fullscreen(app, window, on);
        }
    }
    window.global::<Page>().set_backdrop(Image::default());
}

fn redraw(app: &App, window: &AppWindow, change: impl FnOnce(&mut Draft)) {
    let mut game = lock(&app.game);
    if let Some(draft) = &mut game.draft {
        change(draft);
        show_draft(&game, window);
    }
}

pub(super) fn bind_editor(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Page, on_edit, |app, w| edit(app, w));
    on!(app, window, Page, on_edit_other, |app, w, index| {
        let all = lock(&app.game).library.all();
        let Some(next) = usize::try_from(index).ok().filter(|_| index != w.global::<Page>().get_layout()).and_then(|i| all.get(i)) else { return };
        // Nothing is asked where nothing would be lost.
        if lock(&app.game).draft.as_ref().is_some_and(Draft::is_changed) {
            redraw(app, w, |draft| draft.next = Some(next.id.clone()));
        } else {
            begin(app, w, Some(&next.id));
        }
    });
    on!(app, window, Page, on_go_on, |app, w, save| {
        let draft = lock(&app.game).draft.take();
        let Some(Draft { layout, next: Some(next), .. }) = draft else { return };
        if save {
            set(app, w, |game| drop(game.library.save(named(layout))));
        }
        begin(app, w, Some(&next));
    });
    on!(app, window, Page, on_stay, |app, w| redraw(app, w, |draft| draft.next = None));
    on!(app, window, Page, on_finish, |app, w, save| finish(app, w, save));
    on!(app, window, Page, on_reset, |app, w| redraw(app, w, |draft| {
        draft.layout = draft.before.clone();
        draft.selected = None;
    }));
    on!(app, window, Page, on_select, |app, w, index| redraw(app, w, |draft| draft.selected = usize::try_from(index).ok().filter(|i| *i < draft.layout.controls.len())));
    on!(app, window, Page, on_drag, |app, w, x, y| redraw(app, w, |draft| {
        if let Some(control) = draft.selected.and_then(|i| draft.layout.controls.get_mut(i)) {
            (control.x, control.y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        }
    }));
    on!(app, window, Page, on_add, |app, w, kind| redraw(app, w, |draft| {
        draft.layout.controls.extend(added(kind));
        draft.layout.mend();
        draft.selected = Some(draft.layout.controls.len() - 1);
    }));
    on!(app, window, Page, on_remove, |app, w| redraw(app, w, |draft| {
        if let Some(i) = draft.selected.filter(|i| draft.layout.controls[*i].kind != Kind::Menu) {
            draft.layout.controls.remove(i);
            draft.selected = None;
        }
    }));
    on!(app, window, Page, on_change, |app, w, setting, value| redraw(app, w, |draft| change(&mut draft.layout, draft.selected, setting, value)));
    on!(app, window, Page, on_switch_key, |app, w, name| redraw(app, w, |draft| {
        if let Some(control) = draft.selected.and_then(|i| draft.layout.controls.get_mut(i)) {
            switch_key(control, &name);
        }
    }));
    on!(app, window, Page, on_set_label, |app, w, label| redraw(app, w, |draft| {
        if let Some(control) = draft.selected.and_then(|i| draft.layout.controls.get_mut(i)) {
            control.label = label.trim().into();
        }
    }));
    on!(app, window, Page, on_rename, |app, w, name| redraw(app, w, |draft| draft.layout.name = name.into()));
}
