//! The page that is open, read anew while it is.

use std::{sync::Arc, time::Duration};

use slint::{ComponentHandle, ModelRc, SharedString};
use usbridge_core::api::Capability;

use super::{agent, drawing::{fill, list}};
use crate::{
    app::{App, lock},
    host::{Facts, view::{self}},
    platform,
    session::{images, pads, uplink, usb},
    ui::{AppWindow, Host, HostPage, HostPort, HostUse},
};

/// Opens a page and keeps it up to date until another one is.
pub(super) fn visit(app: &Arc<App>, window: &AppWindow, page: HostPage) {
    let global = window.global::<Host>();
    let visit = {
        let mut host = lock(&app.host);
        host.visit += 1;
        if global.get_page() != page {
            (host.facts, host.shown, host.typing) = Default::default();
            global.set_sections(ModelRc::default());
            global.set_problem(SharedString::default());
            global.set_loading(!matches!(page, HostPage::Control | HostPage::Benchmark));
        }
        host.visit
    };
    global.set_page(page);
    let Some(agent) = agent(app).filter(|_| !matches!(page, HostPage::Control | HostPage::Benchmark)) else { return };
    let app = app.clone();
    app.runtime.clone().spawn(async move {
        while lock(&app.host).visit == visit {
            let with_uplinks = async {
                match page {
                    HostPage::Overview => drop(tokio::join!(uplink::look(&app), pads::look(&app), usb::look(&app))),
                    HostPage::Usb => usb::look(&app).await,
                    HostPage::Storage => images::look(&app).await,
                    _ => {}
                }
            };
            let (facts, ()) = tokio::join!(Facts::load(&agent, page), with_uplinks);
            let wait = facts.as_ref().map_or(Duration::from_secs(5), Facts::poll);
            let takes_images = agent.can(Capability::Disks);
            app.on_ui(move |app, window| {
                if lock(&app.host).visit != visit {
                    return;
                }
                let global = window.global::<Host>();
                match facts {
                    Ok(facts) => {
                        if global.get_loading() {
                            global.set_problem(SharedString::default());
                        }
                        if page == HostPage::Overview {
                            uplink::set_profile(app, facts.profile());
                            pads::follow(app, &facts.devices);
                        }
                        {
                            let mut host = lock(&app.host);
                            (host.facts, host.here, host.usb) = (facts, uplink::here(app), usb::here(app));
                            let found: Vec<_> = host.usb.iter().map(|(found, _)| found.clone()).collect();
                            host.images = images::here(app);
                            host.adds_images = platform::PICKS_FILES && takes_images;
                            host.pads = pads::named(pads::found(app), &found);
                        }
                        show(app, window);
                    }
                    // What was read before stays on screen.
                    Err(error) => global.set_problem(error.to_string().into()),
                }
                global.set_loading(false);
            });
            usbridge_rt::sleep(wait).await;
        }
    });
}

pub(super) fn show(app: &App, window: &AppWindow) {
    let global = window.global::<Host>();
    let mut host = lock(&app.host);
    let sections = view::sections(&host, global.get_page());
    fill(window, &host.shown, &sections);
    host.shown = sections;
    if let Some(port) = view::port(&host.facts) {
        let port = HostPort {
            known: true,
            in_used: port.used.input as i32,
            in_all: port.budget.input as i32,
            out_used: port.used.output as i32,
            out_all: port.budget.output as i32,
            users: list(&port.users, |(name, (input, output))| HostUse { name: name.as_str().into(), share: input.as_str().into(), share_out: output.as_str().into() }),
        };
        global.set_port(port);
    }
}

/// The devices of this computer that the machine is given have changed.
pub fn show_uplinks(app: &Arc<App>, window: &AppWindow) {
    let here = uplink::here(app);
    if std::mem::replace(&mut lock(&app.host).here, here.clone()) != here && window.global::<Host>().get_page() == HostPage::Overview && !window.global::<Host>().get_loading() {
        show(app, window);
    }
}

/// Something about the disk images of this computer is new.
pub fn show_images(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    let here = images::here(app);
    let old = std::mem::replace(&mut lock(&app.host).images, here.clone());
    if old != here && global.get_page() == HostPage::Storage && !global.get_loading() {
        show(app, window);
    }
}

/// One was copied to the KVM, or not.
pub fn copied(app: &Arc<App>, window: &AppWindow) {
    show_images(app, window);
    if window.global::<Host>().get_page() == HostPage::Storage {
        visit(app, window, HostPage::Storage);
    }
}

/// A USB device of this computer has come further on its way.
pub fn show_usb(app: &Arc<App>, window: &AppWindow) {
    let global = window.global::<Host>();
    let here = usb::here(app);
    let old = std::mem::replace(&mut lock(&app.host).usb, here.clone());
    if old != here && matches!(global.get_page(), HostPage::Overview | HostPage::Usb) && !global.get_loading() {
        show(app, window);
    }
}

/// What was typed has been used, or is not wanted any more.
pub(super) fn forget_typing(app: &App, window: &AppWindow) {
    let mut host = lock(&app.host);
    if !host.typing.is_empty() {
        host.typing.clear();
        // The boxes are drawn anew, too.
        host.shown.clear();
        window.global::<Host>().set_sections(ModelRc::default());
    }
}
