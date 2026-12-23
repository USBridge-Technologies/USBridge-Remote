//! Keeps the window and the engine in step.

use std::{future::Future, pin::Pin, sync::{Arc, Mutex, MutexGuard, PoisonError}, time::{Duration, Instant}};

use slint::ComponentHandle;
use tokio::{runtime::Handle, sync::Notify, time::timeout};
use usbridge_agent_admin::{Admin, Result, types::{HostApp, News, Policy, Share}};
use usbridge_agent_host::{autostart::Autostart, window_lock};

use crate::{pages, show, snapshot::Snapshot, tray, ui::{AgentTray, AgentWindow, Dialog, Shell}};

const REFRESH: Duration = Duration::from_secs(2);
/// Every so many refreshes the rarely changing part is read, too.
const SLOW_EVERY: u32 = 5;
/// How long an entered PIN is remembered.
const PIN_LASTS: Duration = Duration::from_secs(5 * 60);
const NOTICE_LASTS: Duration = Duration::from_secs(6);

pub(crate) type Work = Pin<Box<dyn Future<Output = Result<()>> + Send>>;
type Step = Box<dyn FnOnce(&Arc<App>, &AgentWindow) + Send>;

/// What the open dialog is about.
#[derive(Default)]
pub(crate) struct Forms {
    /// Runs once the question is answered with yes.
    pub confirmed: Option<Work>,
    /// Goes on once the PIN is entered.
    pub after_pin: Option<Step>,
    pub share: Option<Share>,
    pub policy: Policy,
    pub app: Option<usize>,
    pub draft: HostApp,
    pub news: Vec<News>,
}

pub struct App {
    pub(crate) admin: Admin,
    pub(crate) autostart: Arc<dyn Autostart>,
    tray: Mutex<Option<slint::Weak<AgentTray>>>,
    /// Why there is no engine, if this program could not start one.
    trouble: Mutex<Option<String>>,
    pub(crate) window: slint::Weak<AgentWindow>,
    pub(crate) forms: Mutex<Forms>,
    runtime: Handle,
    snapshot: Mutex<Option<Arc<Snapshot>>>,
    wake: Notify,
    pin: Mutex<Option<(String, Instant)>>,
    /// The administrator opened the window while guests are connected.
    unlocked: Mutex<bool>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine writes its reasons like Go does, in small letters.
pub(crate) fn sentence(text: &str) -> String {
    let mut letters = text.trim().chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn sentence_of_trouble(why: &str) -> String {
    format!("{}.", sentence(why).trim_end_matches('.'))
}

impl App {
    pub fn new(admin: Admin, autostart: Arc<dyn Autostart>, runtime: Handle, window: &AgentWindow) -> Arc<Self> {
        let app = Arc::new(Self {
            admin,
            autostart,
            tray: Mutex::default(),
            trouble: Mutex::default(),
            runtime,
            window: window.as_weak(),
            forms: Mutex::default(),
            snapshot: Mutex::default(),
            wake: Notify::new(),
            pin: Mutex::default(),
            unlocked: Mutex::default(),
        });
        window.global::<Shell>().set_version(env!("CARGO_PKG_VERSION").into());
        pages::bind(&app, window);
        app
    }

    pub fn start(self: &Arc<Self>) {
        pages::look_at_autostart(self);
        let app = self.clone();
        self.runtime.spawn(async move {
            let mut count = 0;
            loop {
                app.refresh(count % SLOW_EVERY == 0).await;
                count += 1;
                if timeout(REFRESH, app.wake.notified()).await.is_ok() {
                    count = 0;
                }
            }
        });
    }

    /// Reads the engine and shows what is new.
    pub async fn refresh(self: &Arc<Self>, everything: bool) {
        let known = self.snapshot().filter(|_| !everything).map(|s| s.slow.clone());
        let result = Snapshot::read(&self.admin, known).await;
        self.on_ui(move |app, window| match result {
            Ok(new) => {
                tray::update(app, Some(&new));
                app.show(window, new);
            }
            Err(error) => {
                *lock(&app.snapshot) = None;
                tray::update(app, None);
                show::disconnected(window, &lock(&app.trouble).as_deref().map_or_else(|| error.to_string(), sentence_of_trouble));
            }
        });
    }

    pub fn show(self: &Arc<Self>, window: &AgentWindow, new: Snapshot) {
        let old = lock(&self.snapshot).replace(Arc::new(new.clone()));
        let mut unlocked = lock(&self.unlocked);
        *unlocked &= !new.guests.is_empty();
        let locked = show::locked(window, &new, *unlocked);
        window_lock::set(locked || new.slow.window_lock);
        drop(unlocked);
        // An unchanged list keeps its rows, and what the mouse is over.
        if old.as_deref() != Some(&new) {
            show::snapshot(window, old.as_deref(), &new);
        }
    }

    /// Says everything again, after a change of the language.
    pub(crate) fn show_again(self: &Arc<Self>, window: &AgentWindow) {
        let snapshot = self.snapshot();
        tray::update(self, snapshot.as_deref());
        if let Some(s) = snapshot {
            show::snapshot(window, None, &s);
        }
    }

    pub(crate) fn set_trouble(&self, why: Option<String>) {
        *lock(&self.trouble) = why;
    }

    pub(crate) fn set_tray(&self, tray: &AgentTray) {
        *lock(&self.tray) = Some(tray.as_weak());
    }

    pub(crate) fn tray(&self) -> Option<AgentTray> {
        lock(&self.tray).as_ref()?.upgrade()
    }

    pub(crate) fn snapshot(&self) -> Option<Arc<Snapshot>> {
        lock(&self.snapshot).clone()
    }

    pub(crate) fn on_ui(self: &Arc<Self>, update: impl FnOnce(&Arc<Self>, &AgentWindow) + Send + 'static) {
        let app = self.clone();
        // Fails only once the window is gone, when there is nothing to update.
        let _ = self.window.upgrade_in_event_loop(move |window| update(&app, &window));
    }

    pub(crate) fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        self.runtime.spawn(work);
    }

    pub(crate) fn notify(self: &Arc<Self>, text: impl Into<slint::SharedString> + Send + 'static) {
        self.on_ui(|_, window| {
            let text = text.into();
            window.global::<Shell>().set_notice(text.clone());
            let window = window.as_weak();
            slint::Timer::single_shot(NOTICE_LASTS, move || {
                if let Some(window) = window.upgrade()
                    && window.global::<Shell>().get_notice() == text
                {
                    window.global::<Shell>().set_notice(Default::default());
                }
            });
        });
    }

    /// Does it and shows what came of it; a failure is said at the bottom.
    pub(crate) fn run(self: &Arc<Self>, work: impl Future<Output = Result<()>> + Send + 'static) {
        let app = self.clone();
        self.spawn(async move {
            if let Err(error) = work.await {
                app.notify(sentence(&error.to_string()));
                // A switch shows again what is true.
                *lock(&app.snapshot) = None;
            }
            app.wake.notify_one();
        });
    }

    /// The same for an open dialog, which closes on success.
    pub(crate) fn run_dialog<T: Send + 'static>(
        self: &Arc<Self>,
        window: &AgentWindow,
        work: impl Future<Output = Result<T>> + Send + 'static,
        done: impl FnOnce(&Arc<Self>, &AgentWindow, T) + Send + 'static,
    ) {
        let shell = window.global::<Shell>();
        if shell.get_dialog_busy() {
            return;
        }
        shell.set_dialog_busy(true);
        shell.set_dialog_error(Default::default());
        let app = self.clone();
        self.spawn(async move {
            let result = work.await;
            app.on_ui(|app, window| {
                let shell = window.global::<Shell>();
                shell.set_dialog_busy(false);
                match result {
                    Ok(value) => {
                        shell.set_dialog(Dialog::None);
                        done(app, window, value);
                    }
                    Err(error) => shell.set_dialog_error(sentence(&error.to_string()).into()),
                }
            });
            app.wake.notify_one();
        });
    }

    pub(crate) fn open(&self, window: &AgentWindow, dialog: Dialog) {
        let shell = window.global::<Shell>();
        shell.set_dialog_error(Default::default());
        shell.set_dialog(dialog);
    }

    /// Asks before something that takes away or cuts off.
    pub(crate) fn ask(&self, window: &AgentWindow, title: String, note: &str, button: &str, work: impl Future<Output = Result<()>> + Send + 'static) {
        self.offer(window, title, note, button, work);
        window.global::<Shell>().set_ask_dangerous(true);
    }

    /// Asks before something that adds.
    pub(crate) fn offer(&self, window: &AgentWindow, title: String, note: &str, button: &str, work: impl Future<Output = Result<()>> + Send + 'static) {
        lock(&self.forms).confirmed = Some(Box::pin(work));
        let shell = window.global::<Shell>();
        shell.set_ask_title(title.into());
        shell.set_ask_note(note.into());
        shell.set_ask_button(button.into());
        shell.set_ask_dangerous(false);
        self.open(window, Dialog::Confirm);
    }

    /// The PIN entered lately, or none.
    pub(crate) fn pin(&self) -> String {
        let mut pin = lock(&self.pin);
        if pin.as_ref().is_some_and(|(_, at)| at.elapsed() > PIN_LASTS) {
            *pin = None;
        }
        pin.as_ref().map(|(pin, _)| pin.clone()).unwrap_or_default()
    }

    pub(crate) fn remember_pin(&self, pin: String) {
        *lock(&self.pin) = Some((pin, Instant::now())).filter(|(pin, _)| !pin.is_empty());
    }

    pub(crate) fn unlock(&self) {
        *lock(&self.unlocked) = true;
    }

    /// Goes on with `next`, after asking for the PIN if the engine will.
    /// Some changes need it `always`, others only while guests are connected.
    pub(crate) fn with_pin(self: &Arc<Self>, window: &AgentWindow, always: bool, next: impl FnOnce(&Arc<Self>, &AgentWindow) + Send + 'static) {
        let needed = self.snapshot().is_some_and(|s| s.security.configured && (always || s.security.always_require || !s.guests.is_empty()));
        if !needed || !self.pin().is_empty() {
            return next(self, window);
        }
        lock(&self.forms).after_pin = Some(Box::new(next));
        window.global::<Shell>().set_pin(Default::default());
        self.open(window, Dialog::Pin);
    }
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn reasons_start_with_a_capital() {
        assert_eq!(sentence(" the PIN has four digits"), "The PIN has four digits");
        assert_eq!(sentence("язык"), "Язык");
        assert_eq!(sentence(""), "");
    }
}
