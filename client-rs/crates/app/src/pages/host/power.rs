//! The buttons on the front of the machine.

use std::{sync::Arc, time::Duration};

use slint::{ComponentHandle, SharedString};
use usbridge_core::{activity::{Category, Entry}, api::{ApiError, types::PanelButton}};

use super::agent;
use crate::{
    app::App,
    pages::{on, open_dialog},
    ui::{AppWindow, Dialog, Host, Session},
};

fn open_power(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    global.set_power_light(SharedString::default());
    global.set_power_reset(false);
    global.set_power_seconds(0);
    open_dialog(window, Dialog::Power);
    let Some(agent) = agent(app) else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        let Ok(leds) = agent.leds().await else { return };
        app.on_ui(move |_, window| window.global::<Host>().set_power_light(if leds.power { "The machine's power light is on." } else { "The machine's power light is off." }.into()));
    });
}

fn press_power(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    let Some(agent) = agent(app) else { return };
    let (button, what) = if global.get_power_reset() { (PanelButton::Reset, "Pressed the reset button") } else { (PanelButton::Power, "Pressed the power button") };
    let hold = Duration::from_secs(global.get_power_seconds().clamp(0, 10) as u64);
    let this = app.clone();
    app.run_dialog(async move {
        agent.press(button, hold).await?;
        this.on_ui(move |app, window| app.record(Entry::user(Category::Device, what, window.global::<Session>().get_machine().as_str())));
        Ok::<_, ApiError>(())
    });
}

pub(super) fn bind(app: &Arc<App>, window: &AppWindow) {
    on!(app, window, Host, on_open_power, |app, w| open_power(app, w));
    on!(app, window, Host, on_press_power, |app, w| press_power(app, w));
}
