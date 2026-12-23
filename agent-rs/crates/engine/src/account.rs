//! The license of this computer and the owner's USBridge account.

use std::{path::PathBuf, sync::{Arc, Mutex}, time::Duration};

use chrono::{DateTime, Utc};
use serde_json::json;
use tokio::{sync::{Notify, watch}, task::AbortHandle, time::{Instant, sleep}};
use usbridge_agent_admin::types::{Account as Shown, License};

use crate::{Engine, cloud::{Claims, CloudError, Issued}, engine::{EngineError, lock}, files, hwid, streamer::kind::{Family, Kind}};

const RENEW: Duration = Duration::from_secs(6 * 60 * 60);
const AGAIN: Duration = Duration::from_secs(5 * 60);
const TURN: Duration = Duration::from_secs(50 * 60);
const ASK: Duration = Duration::from_secs(2);
const PAYING: Duration = Duration::from_secs(15 * 60);
const SIGNING_IN: Duration = Duration::from_secs(5 * 60);

pub struct Account {
    license: watch::Sender<Option<Claims>>,
    wake: Notify,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The server has answered once, or could not.
    asked: bool,
    paying: Option<AbortHandle>,
    license_trouble: String,
    signing_in: Option<AbortHandle>,
    moving: bool,
    licenses: Vec<License>,
    trouble: String,
}

/// A task that ended by itself waits for nothing any more.
fn goes_on(task: &Option<AbortHandle>) -> bool {
    task.as_ref().is_some_and(|t| !t.is_finished())
}

fn stop(task: &mut Option<AbortHandle>) {
    if let Some(task) = task.take() {
        task.abort();
    }
}

/// A sentence for the window begins with a capital letter.
pub(crate) fn own_words(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

impl Account {
    pub fn new(license: Option<Claims>) -> Self {
        Self { license: watch::Sender::new(license), wake: Notify::new(), state: Mutex::default() }
    }

    /// What is known of the license, as long as it counts.
    pub fn license(&self) -> Option<Claims> {
        self.license.borrow().clone().filter(Claims::counts)
    }

    pub fn license_changes(&self) -> watch::Receiver<Option<Claims>> {
        self.license.subscribe()
    }
}

impl Engine {
    pub fn paid(&self) -> bool {
        self.account.license().is_some_and(|l| l.is_paid())
    }

    pub(crate) fn license_token(&self) -> Option<String> {
        self.account.license().map(|_| self.config().entitlement_token)
    }

    pub(crate) fn license_was_asked(&self) -> bool {
        lock(&self.account.state).asked
    }

    pub(crate) fn license_trouble(&self) -> String {
        lock(&self.account.state).license_trouble.clone()
    }

    pub(crate) fn is_paying(&self) -> bool {
        goes_on(&lock(&self.account.state).paying)
    }

    pub(crate) async fn look_after_license(&self) {
        self.write_license();
        loop {
            let renewed = self.renew_license().await;
            lock(&self.account.state).asked = true;
            self.supply.look();
            tokio::select! {
                () = sleep(if renewed { RENEW } else { AGAIN }) => {}
                () = self.account.wake.notified() => {}
            }
        }
    }

    async fn renew_license(&self) -> bool {
        match self.cloud.license(hwid::get()).await {
            Ok(issued) => self.take_license(&issued).is_ok(),
            Err(CloudError::NoMachine) => true,
            Err(error) => {
                // The present one counts until it ends.
                tracing::warn!(target: "account", %error, "the license is not renewed");
                false
            }
        }
    }

    fn take_license(&self, issued: &Issued) -> Result<(), EngineError> {
        let claims = Claims::read(&issued.token, &self.cloud.sources.backend_key, hwid::get()).ok_or(EngineError::Invalid("the server gave a license that does not count here"))?;
        if self.config().entitlement_token != issued.token {
            self.change(|c| c.entitlement_token = issued.token.clone())?;
        }
        self.account.license.send_replace(Some(claims));
        self.write_license();
        Ok(())
    }

    fn streamer_file(&self, name: &str) -> PathBuf {
        self.streamer.places.data(Family::Usbridge).join(name)
    }

    /// The streamer reads it from a file.
    fn write_license(&self) {
        if let Some(token) = self.license_token()
            && let Err(error) = files::replace(&self.streamer_file("entitlement.token"), token.as_bytes())
        {
            tracing::warn!(target: "account", %error, "the streamer does not get the license");
        }
    }

    pub fn forget_license(&self) -> Result<(), EngineError> {
        self.change(|c| c.entitlement_token.clear())?;
        self.account.license.send_replace(None);
        let _ = std::fs::remove_file(self.streamer_file("entitlement.token"));
        self.account.wake.notify_one();
        Ok(())
    }

    /// Gives the page to pay at, and waits for the license meanwhile.
    pub async fn buy(self: &Arc<Self>, tier: &str) -> Result<String, EngineError> {
        if !["pro", "enterprise"].contains(&tier) {
            return Err(EngineError::Invalid("there is no such plan"));
        }
        let page = self.cloud.checkout(hwid::get(), tier).await?;
        let (engine, tier) = (self.clone(), tier.to_owned());
        let mut state = lock(&self.account.state);
        stop(&mut state.paying);
        state.license_trouble.clear();
        state.paying = Some(tokio::spawn(async move { engine.wait_for_payment(&tier).await }).abort_handle());
        Ok(page)
    }

    async fn wait_for_payment(&self, tier: &str) {
        let until = Instant::now() + PAYING;
        while Instant::now() < until {
            sleep(ASK).await;
            if let Ok(issued) = self.cloud.license(hwid::get()).await
                && issued.status == tier
            {
                match self.take_license(&issued) {
                    Ok(()) => return self.supply.look(),
                    Err(error) => return lock(&self.account.state).license_trouble = error.to_string(),
                }
            }
        }
        lock(&self.account.state).license_trouble = "no payment arrived yet; if you have paid, look again in a moment".into();
    }

    pub fn stop_buying(&self) {
        let mut state = lock(&self.account.state);
        stop(&mut state.paying);
        state.license_trouble.clear();
    }

    // The account.

    pub fn account(&self) -> Shown {
        let config = self.config();
        let state = lock(&self.account.state);
        let mut licenses = state.licenses.clone();
        for license in &mut licenses {
            license.on_this_device = !hwid::get().is_empty() && license.identifier.trim().eq_ignore_ascii_case(hwid::get());
        }
        Shown {
            logged_in: !config.account_token.is_empty(),
            email: config.account_email,
            licenses,
            login_in_progress: goes_on(&state.signing_in),
            rebind_in_progress: state.moving,
            last_error: own_words(&state.trouble),
        }
    }

    fn account_trouble(&self, why: impl ToString) {
        lock(&self.account.state).trouble = why.to_string();
    }

    /// Gives the page to sign in at, and waits for it meanwhile.
    pub async fn sign_in(self: &Arc<Self>) -> Result<String, EngineError> {
        let login = self.cloud.start_login().await.inspect_err(|error| self.account_trouble(error))?;
        let engine = self.clone();
        let mut state = lock(&self.account.state);
        stop(&mut state.signing_in);
        state.trouble.clear();
        state.signing_in = Some(tokio::spawn(async move { engine.wait_for_login(&login.code).await }).abort_handle());
        Ok(login.page)
    }

    async fn wait_for_login(&self, code: &str) {
        let until = Instant::now() + SIGNING_IN;
        while Instant::now() < until {
            sleep(ASK).await;
            // Bad reception for a moment is no reason to give up.
            let Ok(answer) = self.cloud.login_state(code).await else { continue };
            match answer.status.as_str() {
                "expired" => return self.account_trouble("the page is too old; sign in again"),
                "complete" if !answer.token.is_empty() => {
                    if let Err(error) = self.change(|c| (c.account_email, c.account_token) = (answer.email, answer.token)) {
                        return self.account_trouble(error);
                    }
                    return self.load_licenses().await;
                }
                _ => {}
            }
        }
        self.account_trouble("nobody signed in; if you have, try once more");
    }

    pub fn stop_signing_in(&self) {
        let mut state = lock(&self.account.state);
        stop(&mut state.signing_in);
        state.trouble.clear();
    }

    pub fn sign_out(&self) -> Result<(), EngineError> {
        self.change(|c| (c.account_email, c.account_token) = Default::default())?;
        let mut state = lock(&self.account.state);
        stop(&mut state.signing_in);
        state.licenses.clear();
        state.trouble.clear();
        Ok(())
    }

    pub async fn load_licenses(&self) {
        let token = self.config().account_token;
        if token.is_empty() {
            return;
        }
        match self.cloud.licenses(&token).await {
            // Nobody else may have signed in meanwhile.
            Ok(licenses) if self.config().account_token == token => {
                let mut state = lock(&self.account.state);
                state.licenses = licenses;
                state.trouble.clear();
            }
            Ok(_) => {}
            Err(error) => self.account_trouble(error),
        }
    }

    /// Takes a license from another computer.
    pub async fn move_license_here(&self, from: &str) -> Result<(), EngineError> {
        let token = self.config().account_token;
        if token.is_empty() {
            return Err(EngineError::Invalid("sign in first"));
        }
        {
            let mut state = lock(&self.account.state);
            state.moving = true;
            state.trouble.clear();
        }
        let moved = self.cloud.move_license(&token, from, hwid::get()).await;
        lock(&self.account.state).moving = false;
        if let Err(error) = moved {
            self.account_trouble(&error);
            return Err(error.into());
        }
        self.renew_license().await;
        self.supply.look();
        self.load_licenses().await;
        Ok(())
    }

    // Servers for browsers far away. They are part of the paid plans.

    pub(crate) async fn look_after_turn(&self) {
        let mut license = self.account.license_changes();
        loop {
            self.renew_turn().await;
            tokio::select! {
                () = sleep(TURN) => {}
                _ = license.changed() => {}
            }
        }
    }

    async fn renew_turn(&self) {
        let file = self.streamer_file("turn-credentials.json");
        if !self.paid() {
            let _ = std::fs::remove_file(file);
            return;
        }
        if !self.streamer.places.is_downloaded(Kind::Usbridge) {
            return;
        }
        let now = Utc::now().timestamp();
        match self.cloud.turn(hwid::get()).await {
            Ok(turn) => {
                let text = json!({ "urls": turn.servers.urls, "username": turn.servers.username, "credential": turn.servers.credential, "fetched_at": now, "expires_in": turn.expires_in });
                if let Err(error) = files::replace(&file, text.to_string().as_bytes()) {
                    tracing::warn!(target: "account", %error, "the streamer does not get the servers for distant browsers");
                }
            }
            Err(CloudError::Refused(why)) if why == "not_pro" => drop(std::fs::remove_file(file)),
            Err(error) => tracing::warn!(target: "account", %error, "no servers for distant browsers"),
        }
    }
}

/// When a license ends, for the window.
pub(crate) fn end_of(license: &Claims) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(license.ends, 0)
}
