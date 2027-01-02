//! The services behind the window, shared by every page.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use slint::ComponentHandle;
use usbridge_core::{
    account::Account,
    activity::{self, ActivityLog, Entry},
    benchmark,
    connection::SavedConnection,
    fleet::Fleet,
    game,
    logs::LogBuffer,
    settings::{self, Settings, VideoPreferences},
    storage::Storage,
    sync::{ConnectionBook, SyncEngine, cloud::Cloud},
};
use usbridge_rt::Handle;

use crate::{host::Host, pages::{self, benchmark::Bench, game::Game, sharing::Shared}, platform::wifi, session::{Remote, images::Images, uplink::Uplinks, pads::Pads, usb::Usb, clipboard::Clipboard, controls::Controls, touchpad::Touchpad}, tailnet::Tailnet, ui::{AppWindow, Dialog, Shell}};

#[cfg(not(target_arch = "wasm32"))]
use {crate::session::vision::Vision, usbridge_core::mcp::Proxy};
#[cfg(target_arch = "wasm32")]
use crate::pages::mcp::Bridge as Proxy;

const CLOUD_URL: &str = "https://billing.usbridge.io";

pub struct App {
    pub(crate) storage: Storage,
    pub(crate) log: LogBuffer,
    pub(crate) runtime: Handle,
    pub(crate) window: slint::Weak<AppWindow>,
    pub(crate) sync: SyncEngine,
    pub(crate) fleet: Fleet,
    pub(crate) tailnet: Arc<Tailnet>,
    pub(crate) remote: Remote,
    /// Video settings being chosen, not applied yet.
    pub(crate) draft: Mutex<Option<VideoPreferences>>,
    /// What the machine offers to start, and the title last chosen.
    pub(crate) apps: Mutex<Vec<usbridge_core::gamestream::App>>,
    pub(crate) last_app: Mutex<Option<String>>,
    /// The connection a session was last opened for.
    pub(crate) opened: Mutex<Option<SavedConnection>>,
    pub(crate) host: Mutex<Host>,
    pub(crate) sharing: Mutex<Shared>,
    pub(crate) kvm: Mutex<crate::pages::kvm::State>,
    pub(crate) snapshots: Mutex<crate::pages::snapshots::Visit>,
    pub(crate) scripts: Mutex<crate::pages::scripts::State>,
    pub(crate) bench: Mutex<Bench>,
    pub(crate) game: Mutex<Game>,
    /// The game controls over the picture.
    pub(crate) controls: Arc<Controls>,
    /// The picture itself, where it is one.
    pub(crate) touchpad: Arc<Touchpad>,
    /// For AI assistants, while it is switched on.
    pub(crate) mcp: Mutex<Option<Proxy>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) vision: Vision,
    pub(crate) clipboard: Clipboard,
    pub(crate) uplinks: Uplinks,
    pub(crate) pads: Pads,
    pub(crate) usb: Usb,
    pub(crate) images: Images,
    /// While something is streamed.
    pub(crate) wifi: Mutex<Option<wifi::Quiet>>,
    me: Weak<Self>,
    settings: Mutex<Settings>,
    activity: Mutex<ActivityLog>,
    /// The machines on screen, in order. The list can change under an open
    /// menu, so an action finds its machine here and not by position.
    pub(crate) shown: Mutex<Vec<SavedConnection>>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn new(storage: Storage, log: LogBuffer, runtime: Handle, window: &AppWindow) -> Arc<Self> {
        let account = Arc::new(Account::load(storage.clone(), Cloud::new(CLOUD_URL)));
        let book = Arc::new(ConnectionBook::load(storage.clone()));
        let app = Arc::new_cyclic(|me| Self {
            me: me.clone(),
            draft: Mutex::default(),
            apps: Mutex::default(),
            last_app: Mutex::default(),
            opened: Mutex::default(),
            sharing: Mutex::default(),
            host: Mutex::default(),
            kvm: Mutex::default(),
            snapshots: Mutex::default(),
            scripts: Mutex::default(),
            bench: Mutex::new(Bench::new(storage.load(benchmark::FILE))),
            game: Mutex::new(Game::new(storage.load(game::FILE))),
            controls: Arc::new(Controls::new(me.clone())),
            touchpad: Arc::new(Touchpad::new(me.clone())),
            mcp: Mutex::default(),
            #[cfg(not(target_arch = "wasm32"))]
            vision: Vision::default(),
            clipboard: Clipboard::default(),
            uplinks: Uplinks::default(),
            pads: Pads::default(),
            usb: Usb::default(),
            images: Images::default(),
            wifi: Mutex::default(),
            sync: SyncEngine::new(account, book),
            fleet: Fleet::load(storage.clone()),
            tailnet: Arc::new(Tailnet::new(storage.path("tailnet"), runtime.clone())),
            remote: Remote::default(),
            settings: Mutex::new(storage.load(settings::FILE)),
            activity: Mutex::new(storage.load(activity::FILE)),
            shown: Mutex::default(),
            window: window.as_weak(),
            storage,
            log,
            runtime,
        });
        pages::bind(&app, window);
        app
    }

    /// Starts the background work: probing machines and syncing.
    pub fn start(self: &Arc<Self>) {
        pages::start(self);
    }

    /// Shows what a `usbridge://` link would add; the user decides.
    pub fn open_link(self: &Arc<Self>, window: &AppWindow, link: &str) {
        pages::open_link(self, window, link);
    }

    /// Puts back what this app changed on a machine, once its window is gone.
    /// A page just goes, and has changed nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn close(self: &Arc<Self>) {
        pages::benchmark::finish(self);
        crate::session::usb::finish(self);
        crate::session::images::finish(self);
    }

    /// For what outlives a call but must not keep the app.
    pub(crate) fn me(&self) -> Weak<Self> {
        self.me.clone()
    }

    pub(crate) fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub(crate) fn change_settings(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = lock(&self.settings);
        change(&mut settings);
        self.save(settings::FILE, &*settings);
    }

    pub(crate) fn activity(&self) -> MutexGuard<'_, ActivityLog> {
        lock(&self.activity)
    }

    pub(crate) fn record(&self, entry: Entry) {
        let mut activity = self.activity();
        activity.record(entry);
        self.save(activity::FILE, &*activity);
    }

    pub(crate) fn save(&self, file: &str, value: &impl serde::Serialize) {
        if let Err(error) = self.storage.save(file, value) {
            tracing::error!(target: "storage", %error, file, "could not save");
        }
    }

    /// Runs `update` on the UI thread, from any thread.
    pub(crate) fn on_ui(self: &Arc<Self>, update: impl FnOnce(&Arc<Self>, &AppWindow) + Send + 'static) {
        let app = self.clone();
        // Fails only once the window is gone, when there is nothing to update.
        let _ = self.window.upgrade_in_event_loop(move |window| update(&app, &window));
    }

    pub(crate) fn notify(self: &Arc<Self>, text: impl Into<slint::SharedString> + Send + 'static) {
        self.on_ui(move |_, window| window.global::<Shell>().set_notice(text.into()));
    }

    /// Runs what a dialog confirmed: it shows as busy, closes on success and
    /// shows the error otherwise.
    pub(crate) fn run_dialog<E: std::fmt::Display>(self: &Arc<Self>, work: impl Future<Output = Result<(), E>> + Send + 'static) {
        let app = self.clone();
        set_dialog(self, true, String::new());
        self.runtime.spawn(async move {
            let error = work.await.err().map(|e| e.to_string());
            app.on_ui(|app, window| {
                if error.is_none() {
                    window.global::<Shell>().set_dialog(Dialog::None);
                }
                set_dialog(app, false, error.unwrap_or_default());
                pages::refresh(app, window);
            });
        });
    }
}

fn set_dialog(app: &Arc<App>, busy: bool, error: String) {
    app.on_ui(move |_, window| {
        let shell = window.global::<Shell>();
        shell.set_dialog_busy(busy);
        shell.set_dialog_error(error.into());
    });
}
