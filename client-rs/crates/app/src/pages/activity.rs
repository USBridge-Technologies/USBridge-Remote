use std::sync::Arc;

use chrono::{Local, TimeDelta, Utc};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use usbridge_core::activity::{Actor, Category, Entry, Filter, to_csv, to_json};

use super::on;
use crate::{app::App, model, ui::{Activity, ActivityRow, AppWindow, Detail}};

const CATEGORIES: [(Category, &str); 6] = [
    (Category::Connection, "Connection"),
    (Category::Video, "Video"),
    (Category::Storage, "Storage"),
    (Category::Device, "Device"),
    (Category::Settings, "Settings"),
    (Category::Account, "Account"),
];

/// In the order of the choices; the last is any time.
const PERIODS: [i64; 3] = [1, 7, 30];

/// The choice at `index`, where 0 stands for "all".
fn chosen<T: Clone>(index: i32, choices: &[T]) -> Option<T> {
    choices.get(usize::try_from(index).ok()?.checked_sub(1)?).cloned()
}

fn filter(app: &App, window: &AppWindow) -> Filter {
    let global = window.global::<Activity>();
    let targets: Vec<String> = app.activity().targets().into_iter().map(str::to_owned).collect();
    Filter {
        text: global.get_search().into(),
        since: PERIODS.get(global.get_period() as usize).map(|&days| Utc::now() - TimeDelta::days(days)),
        category: chosen(global.get_category(), &CATEGORIES.map(|c| c.0)),
        actor: chosen(global.get_actor(), &[Actor::User, Actor::Agent]),
        target: chosen(global.get_target(), &targets),
    }
}

fn row(entry: &Entry) -> ActivityRow {
    let details: Vec<Detail> = entry.details.iter().map(|(name, value)| Detail { name: name.as_str().into(), value: value.as_str().into() }).collect();
    ActivityRow {
        time: entry.at.with_timezone(&Local).format("%b %e, %H:%M:%S").to_string().into(),
        action: entry.action.as_str().into(),
        category: CATEGORIES.iter().find(|c| c.0 == entry.category).map_or("", |c| c.1).into(),
        actor: if entry.actor == Actor::User { "User" } else { "Agent" }.into(),
        target: entry.target.as_str().into(),
        details: ModelRc::new(VecModel::from(details)),
    }
}

pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Activity>();
    let filter = filter(app, window);
    let activity = app.activity();
    let targets = std::iter::once("All targets").chain(activity.targets()).map(SharedString::from).collect();
    model::update(&global.get_targets(), targets, |m| global.set_targets(m));
    model::update(&global.get_rows(), activity.select(&filter).map(row).collect(), |m| global.set_rows(m));
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Activity, on_changed, |app, w| {
        w.global::<Activity>().set_expanded(-1);
        refresh(app, w);
    });
    on!(app, window, Activity, on_expand, |_app, w, index| {
        let global = w.global::<Activity>();
        global.set_expanded(if global.get_expanded() == index { -1 } else { index });
    });
    on!(app, window, Activity, on_export_csv, |app, w| {
        // Before taking the log, which the filter reads as well.
        let filter = filter(app, w);
        let text = to_csv(app.activity().select(&filter));
        super::export(app, "usbridge-activity", "csv", &text);
    });
    on!(app, window, Activity, on_export_json, |app, w| {
        let filter = filter(app, w);
        let text = to_json(app.activity().select(&filter));
        super::export(app, "usbridge-activity", "json", &text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_means_all() {
        assert_eq!(chosen(0, &["a", "b"]), None);
        assert_eq!(chosen(2, &["a", "b"]), Some("b"));
        assert_eq!((chosen(3, &["a"]), chosen(-1, &["a"])), (None, None));
    }
}
