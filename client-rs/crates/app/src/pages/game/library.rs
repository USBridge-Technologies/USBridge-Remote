//! The list of games and their layouts, in the menu.

use std::sync::Arc;

use slint::{ComponentHandle, Image};
use usbridge_core::{connection::SavedConnection, game::{Layout, Library}};

use super::state::set;
use crate::{app::{App, lock}, platform, ui::{AppWindow, Game as Page, GameRow, Session, SessionMenu, SessionPhase}};

/// The menu's games, and the variants of the open one.
pub(super) fn rows(library: &Library, active: &str, open: Option<&str>) -> Vec<GameRow> {
    let mut rows = Vec::new();
    for group in library.groups() {
        let chosen = group.variants.iter().find(|v| v.id == active);
        let first = chosen.unwrap_or(&group.variants[0]);
        let opens = group.variants.len() > 1;
        let is_open = opens && open == Some(group.name.as_str());
        rows.push(GameRow {
            id: if opens { format!("game:{}", group.name) } else { first.id.clone() }.into(),
            text: group.name.as_str().into(),
            pad: first.uses_pad(),
            selected: chosen.is_some(),
            opens,
            open: is_open,
            nested: false,
        });
        if is_open {
            rows.extend(group.variants.iter().map(|v| GameRow {
                id: v.id.as_str().into(),
                text: if v.uses_pad() { "Gamepad" } else { "Keyboard and mouse" }.into(),
                pad: v.uses_pad(),
                selected: v.id == active,
                opens: false,
                open: false,
                nested: true,
            }));
        }
    }
    rows
}

pub(super) fn pad_name(pad: &str) -> String {
    match pad {
        "LT" => "Left Trigger (LT)".into(),
        "RT" => "Right Trigger (RT)".into(),
        "LB" => "Left Bumper (LB)".into(),
        "RB" => "Right Bumper (RB)".into(),
        "LS" => "Left Stick Click".into(),
        "RS" => "Right Stick Click".into(),
        "UP" => "D-pad Up".into(),
        "DOWN" => "D-pad Down".into(),
        "LEFT" => "D-pad Left".into(),
        "RIGHT" => "D-pad Right".into(),
        "BACK" => "Back / Select".into(),
        "START" => "Start / Menu".into(),
        "GUIDE" => "Guide".into(),
        other => format!("Button {other}"),
    }
}

/// The button over the picture.
pub(crate) fn open_menu(_app: &Arc<App>, window: &AppWindow) {
    let session = window.global::<Session>();
    if session.get_phase() == SessionPhase::Live {
        session.set_menu(SessionMenu::GameQuick);
    }
}

/// Another machine: it has a layout of its own, and starts without.
pub(in crate::pages) fn meet(app: &Arc<App>, window: &AppWindow, connection: &SavedConnection) {
    lock(&app.game).machine = connection.place().to_owned();
    leave(app, window);
}

pub(in crate::pages) fn leave(app: &Arc<App>, window: &AppWindow) {
    set(app, window, |game| {
        (game.on, game.folded, game.open, game.draft, game.area) = (false, false, None, None, None);
    });
    window.global::<Page>().set_backdrop(Image::default());
}

pub(super) fn switch(app: &Arc<App>, window: &AppWindow, on: bool) {
    set(app, window, |game| (game.on, game.folded) = (on, false));
    // A phone is held sideways for a game.
    if platform::HANDHELD {
        crate::pages::session::set_fullscreen(app, window, on);
    }
}

pub(super) fn choose(app: &Arc<App>, window: &AppWindow, id: &str) {
    if let Some(name) = id.strip_prefix("game:") {
        return set(app, window, |game| game.open = (game.open.as_deref() != Some(name)).then(|| name.to_owned()));
    }
    set(app, window, |game| {
        let machine = game.machine.clone();
        game.library.active.insert(machine, id.to_owned());
    });
    window.global::<Session>().set_menu(SessionMenu::None);
    switch(app, window, true);
}

pub(super) fn paste(app: &Arc<App>, window: &AppWindow) {
    let layout = platform::read_text().ok_or_else(|| "There is no text in the clipboard.".to_owned()).and_then(|text| Layout::from_code(&text).map_err(|e| e.to_string()));
    match layout {
        Ok(layout) => {
            let name = layout.name.clone();
            let mut id = String::new();
            set(app, window, |game| id = game.library.save(layout));
            choose(app, window, &id);
            app.notify(format!("{name} was added."));
        }
        Err(error) => app.notify(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_shows_its_variants_when_it_is_open() {
        let library = Library::default();
        let closed = rows(&library, "preset-silksong-pad", None);
        assert_eq!(closed.iter().map(|r| (r.text.as_str(), r.pad, r.selected, r.opens)).collect::<Vec<_>>(), [
            ("GTA V", false, false, true), ("Hollow Knight: Silksong", true, true, true), ("Metin2", false, false, false), ("WASD", false, false, false),
        ]);
        let open = rows(&library, "preset-silksong-pad", Some("Hollow Knight: Silksong"));
        assert_eq!(open.len(), 6);
        assert!(open[2].nested && !open[2].selected && open[3].selected && open[3].id == "preset-silksong-pad");
    }
}
