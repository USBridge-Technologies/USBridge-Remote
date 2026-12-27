use std::sync::Arc;

use slint::{ComponentHandle, SharedString};
use usbridge_core::logs::{Filter, Line, Severity};

use super::on;
use crate::{app::App, model, ui::{AppLog, AppWindow, Level, LogRow}};

fn selected(app: &App, window: &AppWindow) -> Vec<Line> {
    let global = window.global::<AppLog>();
    let severity = match global.get_level() {
        1 => Some(Severity::Info),
        2 => Some(Severity::Warn),
        3 => Some(Severity::Error),
        _ => None,
    };
    let module = usize::try_from(global.get_module() - 1).ok().and_then(|i| app.log.modules().into_iter().nth(i));
    app.log.select(&Filter::new(&global.get_search(), severity, module))
}

fn row(line: &Line) -> LogRow {
    LogRow {
        time: line.at.format("%H:%M:%S%.3f").to_string().into(),
        level: match line.severity {
            Severity::Info => Level::Info,
            Severity::Warn => Level::Warn,
            Severity::Error => Level::Error,
        },
        tag: match line.severity {
            Severity::Info => "INF",
            Severity::Warn => "WRN",
            Severity::Error => "ERR",
        }
        .into(),
        module: line.module.as_str().into(),
        text: line.text.as_str().into(),
    }
}

pub fn refresh(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<AppLog>();
    let modules = std::iter::once("All modules".into()).chain(app.log.modules().into_iter().map(SharedString::from)).collect();
    model::update(&global.get_modules(), modules, |m| global.set_modules(m));
    model::update(&global.get_rows(), selected(app, window).iter().map(row).collect(), |m| global.set_rows(m));
}

fn text(app: &App, window: &AppWindow) -> String {
    selected(app, window).iter().map(|line| format!("{line}\n")).collect()
}

pub fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, AppLog, on_changed, |app, w| refresh(app, w));
    on!(app, window, AppLog, on_copy, |app, w| super::copy(app, text(app, w), "Log copied"));
    on!(app, window, AppLog, on_save, |app, w| super::export(app, "usbridge-client", "log", text(app, w)));
    on!(app, window, AppLog, on_clear, |app, w| {
        app.log.clear();
        refresh(app, w);
    });
}
