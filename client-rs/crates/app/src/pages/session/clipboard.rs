//! The clipboard, sent, fetched or typed.

use std::sync::Arc;

use slint::ComponentHandle;

use super::set;
use crate::{app::App, pages::on, platform, session::clipboard::{self, Ask}, ui::{AppWindow, Session}};

pub(super) fn type_clipboard(app: &Arc<App>) {
    let Some(media) = app.remote.media() else { return };
    match platform::read_text() {
        Some(text) => media.text(&text),
        None => app.notify("There is no text in the clipboard."),
    }
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Session, on_type_clipboard, |app, _w| type_clipboard(app));
    on!(app, window, Session, on_send_clipboard, |app, _w| clipboard::ask(app, Ask::Send));
    on!(app, window, Session, on_get_clipboard, |app, _w| clipboard::ask(app, Ask::Get));
    on!(app, window, Session, on_toggle_clipboard_sync, |app, w| set(app, w, |s| s.clipboard_sync = !s.clipboard_sync));
}
