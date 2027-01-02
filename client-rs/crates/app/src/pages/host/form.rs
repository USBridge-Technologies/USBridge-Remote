//! Questions to answer before something is done with the machine.

use std::sync::Arc;

use slint::{ComponentHandle, Model, ModelRc};
use usbridge_core::{activity::{Category, Entry}, api::Capability};

use super::{agent, drawing::texts, page::{forget_typing, visit}};
use crate::{
    app::{App, lock},
    host::forms::{Act, Form, Input},
    model,
    pages::{on, open_dialog},
    ui::{AppWindow, Asked, Dialog, Host, HostField, Session, Shell},
};

pub(super) fn ask(app: &Arc<App>, window: &AppWindow, act: Act) {
    let can_be_main = agent(app).is_some_and(|a| a.can(Capability::DisplayMain));
    let form = {
        let mut host = lock(&app.host);
        let form = Form::of(act, &host.facts, can_be_main);
        host.form = Some(form.clone());
        form
    };
    let global = window.global::<Host>();
    global.set_form_title(form.title.as_str().into());
    global.set_form_note(form.note.as_str().into());
    global.set_form_confirm(form.confirm.into());
    global.set_form_dangerous(form.dangerous);
    global.set_fields(ModelRc::default());
    show_fields(window, &form);
    open_dialog(window, Dialog::Host);
}

fn show_fields(window: &AppWindow, form: &Form) {
    let global = window.global::<Host>();
    let fields = form.asked().map(|(index, f)| HostField {
        index: index as i32,
        name: f.name.as_str().into(),
        hint: f.hint.as_str().into(),
        value: f.value.as_str().into(),
        asked: match f.input {
            Input::Text => Asked::Text,
            Input::Choice(_) => Asked::Choice,
            Input::Switch => Asked::Switch,
        },
        options: if let Input::Choice(options) = &f.input { texts(options) } else { ModelRc::default() },
        choice: f.value.parse().unwrap_or(0),
    });
    let fields: Vec<_> = fields.collect();
    let same = global.get_fields().iter().map(|f| f.index).eq(fields.iter().map(|f| f.index));
    // A text box keeps what was typed even when its row is about something else.
    model::update(&if same { global.get_fields() } else { ModelRc::default() }, fields, |m| global.set_fields(m));
}

fn submit(app: &Arc<App>) {
    let (form, facts) = {
        let host = lock(&app.host);
        (host.form.clone(), host.facts.clone())
    };
    let (Some(form), Some(agent)) = (form, agent(app)) else { return };
    let this = app.clone();
    app.run_dialog(async move {
        let title = form.title.clone();
        form.submit(&agent, &facts).await?;
        this.on_ui(move |app, window| {
            app.record(Entry::user(Category::Settings, title.trim_end_matches('?'), window.global::<Session>().get_machine().as_str()));
            {
                let mut host = lock(&app.host);
                host.modes.remove("emulation");
                host.modes.retain(|id, _| !id.starts_with("address:"));
            }
            forget_typing(app, window);
            visit(app, window, window.global::<Host>().get_page());
        });
        Ok::<_, String>(())
    });
}

pub(super) fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Host, on_edit, |app, w, index, value| {
        let form = {
            let mut host = lock(&app.host);
            let Some(form) = &mut host.form else { return };
            if let Some(field) = form.fields.get_mut(index as usize) {
                field.value = value.into();
            }
            form.clone()
        };
        show_fields(w, &form);
    });
    on!(app, window, Host, on_submit, |app, _w| submit(app));
    on!(app, window, Host, on_dismiss, |app, w| {
        w.global::<Shell>().set_dialog(Dialog::None);
        lock(&app.host).form = None;
    });
}
