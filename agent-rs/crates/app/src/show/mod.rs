//! Puts a snapshot on the screens.

mod parts;
mod rights;
mod overview;
mod access;
mod streaming;
mod network;
mod system;
mod account;

use slint::ComponentHandle;
use usbridge_agent_admin::types::*;

use crate::{scale, snapshot::Snapshot, ui::{self, AgentWindow, Shell}, words::{self, tr}};
use access::access;
use account::account;
use network::network;
use overview::overview;
use streaming::{apps, streaming};
use system::system;

pub use parts::qr;
pub(crate) use parts::list;
pub use rights::preset;
pub(crate) use rights::{preset_policy, rights, set_right, set_usb};
pub(crate) use overview::needs_attention;
pub use streaming::POWER_MODES;

pub fn disconnected(window: &AgentWindow, why: &str) {
    let shell = window.global::<Shell>();
    shell.set_trouble(format!("{why} {}", tr!("This window opens by itself once it runs.")).into());
    shell.set_connected(false);
    shell.set_dialog(ui::Dialog::None);
}

/// Hides everything while a guest with limited rights is connected.
pub fn locked(window: &AgentWindow, s: &Snapshot, unlocked: bool) -> bool {
    let shell = window.global::<Shell>();
    let lock = !s.guests.is_empty() && !unlocked;
    if lock && !shell.get_locked() {
        shell.set_dialog(ui::Dialog::None);
        shell.set_dialog_error(Default::default());
        shell.set_pin(Default::default());
        window.global::<ui::Overview>().set_code_shown(false);
    }
    shell.set_locked_for(s.guests.iter().map(Guest::name).collect::<Vec<_>>().join(", ").into());
    shell.set_locked(lock);
    window.global::<ui::Access>().set_pin_set(s.security.configured);
    lock
}

pub fn snapshot(window: &AgentWindow, old: Option<&Snapshot>, s: &Snapshot) {
    let shell = window.global::<Shell>();
    shell.set_machine(s.tailscale.me.host_name.as_str().into());
    shell.set_streaming(s.active || !s.guests.is_empty());
    overview(window, old, s);
    access(window, s);
    streaming(window, s);
    apps(window, s);
    network(window, old, s);
    system(window, s);
    account(window, s);
    let preferences = window.global::<ui::Preferences>();
    preferences.set_channel(s.slow.test_channel.into());
    preferences.set_language(words::language() as i32);
    preferences.set_scale(scale::scale() as i32);
    preferences.set_window_lock(s.slow.window_lock);
    shell.set_connected(true);
}
