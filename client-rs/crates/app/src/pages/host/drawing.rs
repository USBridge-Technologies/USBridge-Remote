//! The rows of a page, for the window to draw.

use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};


use crate::{
    host::view::{self},
    ui::{AppWindow, Host, HostAction, HostEntry, HostRow, HostSection, HostTag},
};

pub(super) fn texts(all: &[String]) -> ModelRc<SharedString> {
    if all.is_empty() { ModelRc::default() } else { ModelRc::new(VecModel::from(all.iter().map(SharedString::from).collect::<Vec<_>>())) }
}

pub(super) fn list<T: Clone + 'static, S>(all: &[S], make: impl Fn(&S) -> T) -> ModelRc<T> {
    if all.is_empty() { ModelRc::default() } else { Rc::new(VecModel::from(all.iter().map(make).collect::<Vec<_>>())).into() }
}

fn drawn_actions(all: &[view::Action]) -> ModelRc<HostAction> {
    list(all, |a| HostAction { id: a.id.as_str().into(), text: a.text.as_str().into(), strong: a.strong, danger: a.danger, locked: a.locked, explains: a.explains })
}

fn drawn_entry(e: &view::Entry) -> HostEntry {
    HostEntry { text: e.text.as_str().into(), sign: e.sign, switchable: e.switch.is_some(), checked: e.switch == Some(true), danger: e.danger, locked: e.locked }
}

fn drawn_row(r: &view::Row) -> HostRow {
    HostRow {
        id: r.id.as_str().into(),
        look: r.look,
        sign: r.sign,
        title: r.title.as_str().into(),
        note: r.note.as_str().into(),
        detail: r.detail.as_str().into(),
        example: r.example,
        warning: r.warning.as_str().into(),
        tags: list(&r.tags, |t| HostTag { text: t.text.as_str().into(), lit: t.lit, outgoing: t.outgoing }),
        control: r.control,
        on: r.on,
        locked: r.locked,
        asked: r.asked,
        value: r.value.as_str().into(),
        unit: r.unit.as_str().into(),
        options: texts(&r.options),
        choice: r.choice as i32,
        actions: drawn_actions(&r.actions),
        menu: list(&r.menu, drawn_entry),
        metered: r.share.is_some(),
        share: r.share.unwrap_or_default(),
        level: r.level,
    }
}

fn drawn_section(s: &view::Section, rows: ModelRc<HostRow>) -> HostSection {
    let picker = s.picker.clone().unwrap_or_default();
    let (share, usage) = s.usage.clone().unwrap_or_default();
    HostSection {
        title: s.title.as_str().into(),
        count: s.count.as_str().into(),
        picker: picker.id.as_str().into(),
        options: texts(&picker.options),
        choice: picker.choice as i32,
        locked: picker.locked,
        actions: drawn_actions(&s.actions),
        usage: usage.as_str().into(),
        share,
        folds: s.folds,
        rows,
    }
}

/// Puts `sections` on the page. Rows that are still about the same things are
/// kept: drawn anew, they would close an open menu or drop what is typed.
pub fn fill(window: &AppWindow, before: &[view::Section], sections: &[view::Section]) {
    let global = window.global::<Host>();
    let about = |all: &[view::Section]| all.iter().map(|s| (s.title.clone(), s.rows.iter().map(|r| (r.id.clone(), r.look)).collect::<Vec<_>>())).collect::<Vec<_>>();
    let shown = global.get_sections();
    if before.is_empty() || shown.row_count() != sections.len() || about(before) != about(sections) {
        return global.set_sections(list(sections, |s| drawn_section(s, list(&s.rows, drawn_row))));
    }
    for (index, (old, new)) in before.iter().zip(sections).enumerate() {
        let Some(rows) = shown.row_data(index).map(|s| s.rows) else { continue };
        for (index, _) in old.rows.iter().zip(&new.rows).enumerate().filter(|(_, (old, new))| old != new) {
            rows.set_row_data(index, drawn_row(&new.rows[index]));
        }
        if (&old.count, &old.picker, &old.actions, &old.usage) != (&new.count, &new.picker, &new.actions, &new.usage) {
            shown.set_row_data(index, drawn_section(new, rows));
        }
    }
}
