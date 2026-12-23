use std::{path::PathBuf, sync::Arc, time::Duration};

use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, Request, StatusCode, body::Bytes};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use tokio::time::timeout;

use crate::{transport::{self, Stream}, types::*};

const QUICK: Duration = Duration::from_secs(10);
/// Sign-ins and questions the system asks the user.
const PATIENT: Duration = Duration::from_secs(90);
/// A streamer over a slow line.
const DOWNLOAD: Duration = Duration::from_secs(20 * 60);
const LARGEST_ANSWER: usize = 8 << 20;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("The agent's engine is not running.")]
    Unreachable(#[source] std::io::Error),
    #[error("The agent's engine did not answer in time.")]
    TimedOut,
    #[error("The connection to the agent's engine broke off.")]
    Broken,
    /// In the engine's words.
    #[error("{0}")]
    Refused(String),
    #[error("The agent's engine gave an answer this version does not know.")]
    Unknown,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Is<T> {
    value: T,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
}

/// Any answer: calls that only do something give `{}`.
#[derive(Deserialize)]
struct Done {}

/// Calls to the engine; cheap to clone.
#[derive(Clone)]
pub struct Admin {
    path: Arc<PathBuf>,
}

async fn exchange(stream: Box<dyn Stream>, request: Request<Full<Bytes>>) -> Result<(StatusCode, Bytes)> {
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(|_| Error::Broken)?;
    let answer = async {
        let answer = sender.send_request(request).await.map_err(|_| Error::Broken)?;
        let status = answer.status();
        let body = Limited::new(answer.into_body(), LARGEST_ANSWER).collect().await.map_err(|_| Error::Broken)?;
        Ok((status, body.to_bytes()))
    };
    tokio::pin!(connection);
    tokio::pin!(answer);
    let mut open = true;
    loop {
        tokio::select! {
            result = &mut answer => return result,
            _ = &mut connection, if open => open = false,
        }
    }
}

impl Admin {
    pub fn new(path: PathBuf) -> Self {
        Self { path: Arc::new(path) }
    }

    async fn call<T: DeserializeOwned>(&self, method: Method, uri: &str, body: Option<serde_json::Value>, patience: Duration) -> Result<T> {
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "agent")
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(body)))
            .map_err(|_| Error::Unknown)?;
        let (status, body) = timeout(patience, async {
            let stream = transport::connect(&self.path).await.map_err(Error::Unreachable)?;
            exchange(stream, request).await
        })
        .await
        .map_err(|_| Error::TimedOut)??;
        if !status.is_success() {
            let refusal = serde_json::from_slice::<Refusal>(&body).map(|r| r.error);
            return Err(refusal.map_or(Error::Unknown, Error::Refused));
        }
        serde_json::from_slice(&body).map_err(|error| {
            // The body may hold keys.
            tracing::warn!(target: "admin", uri, line = error.line(), column = error.column(), "unreadable answer");
            Error::Unknown
        })
    }

    async fn get<T: DeserializeOwned>(&self, uri: &str) -> Result<T> {
        self.call(Method::GET, uri, None, QUICK).await
    }

    /// Lists come as `null` when empty.
    async fn list<T: DeserializeOwned>(&self, uri: &str) -> Result<Vec<T>> {
        Ok(self.get::<Option<Vec<T>>>(uri).await?.unwrap_or_default())
    }

    async fn is(&self, uri: &str) -> Result<bool> {
        Ok(self.get::<Is<bool>>(uri).await?.value)
    }

    async fn says(&self, uri: &str) -> Result<String> {
        Ok(self.get::<Is<String>>(uri).await?.value)
    }

    async fn post<T: DeserializeOwned>(&self, uri: &str, body: serde_json::Value) -> Result<T> {
        self.call(Method::POST, uri, Some(body), PATIENT).await
    }

    async fn tell(&self, uri: &str, body: serde_json::Value) -> Result<()> {
        self.post::<Done>(uri, body).await.map(drop)
    }

    // The machine.

    /// The engine ends, so that another one can work.
    pub async fn make_room(&self) -> Result<()> {
        self.tell("/engine/relinquish", json!({})).await
    }

    pub async fn config(&self) -> Result<Config> {
        self.get("/config").await
    }
    /// Every client that uses the old key has to be paired again.
    pub async fn regenerate_key(&self) -> Result<Config> {
        self.post("/token/regenerate-master-key", json!({})).await
    }
    pub async fn listen_on(&self, host: &str, port: u16) -> Result<Config> {
        self.post("/token/listen-addr", json!({ "host": host, "port": port })).await
    }
    pub async fn set_https(&self, port: u16, enabled: bool) -> Result<Config> {
        self.post("/token/tls-addr", json!({ "port": port, "enabled": enabled })).await
    }
    pub async fn certificate(&self) -> Result<Certificate> {
        self.get("/token/cert-status").await
    }
    pub async fn retry_certificate(&self) -> Result<()> {
        self.tell("/token/retry-device-cert", json!({})).await
    }
    pub async fn device_hostname(&self) -> Result<String> {
        self.says("/token/device-hostname").await
    }

    // The streamer.

    pub async fn streamer_running(&self) -> Result<bool> {
        self.is("/token/streamer-running").await
    }
    pub async fn session_active(&self) -> Result<bool> {
        self.is("/token/session-active").await
    }
    pub async fn streamer_name(&self) -> Result<String> {
        self.says("/token/streamer-name").await
    }
    pub async fn restart_streamer(&self) -> Result<()> {
        self.tell("/token/restart-sunshine", json!({})).await
    }
    pub async fn entitlement(&self) -> Result<Entitlement> {
        self.get("/token/entitlement-status").await
    }
    /// Downloads the streamer first if it is not here.
    pub async fn choose_streamer(&self, kind: &str) -> Result<()> {
        // The engine downloads the others itself, but not its own.
        if kind == "rustshine" && !self.entitlement().await?.rustshine_staged {
            self.download_usbridge_streamer().await?;
        }
        self.call::<Done>(Method::POST, "/token/set-stream-backend", Some(json!({ "kind": kind })), DOWNLOAD).await.map(drop)
    }
    /// Until it is here; the engine answers at once and goes on by itself.
    async fn download_usbridge_streamer(&self) -> Result<()> {
        self.tell("/token/download-rustshine", json!({})).await?;
        let mut started = false;
        for tick in 0..DOWNLOAD.as_secs() {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let status = self.entitlement().await?;
            if status.rustshine_staged {
                return Ok(());
            }
            started |= status.download_in_progress;
            if !status.download_in_progress && (started || tick >= 10) {
                let why = if status.last_error.is_empty() { "the USBridge Streamer could not be downloaded".into() } else { status.last_error };
                return Err(Error::Refused(why));
            }
        }
        Err(Error::TimedOut)
    }
    pub async fn check_streamer_update(&self, kind: &str) -> Result<()> {
        self.tell(&format!("/token/check-{kind}-update"), json!({})).await
    }
    pub async fn streamer_test_channel(&self, kind: &str) -> Result<bool> {
        #[derive(Deserialize)]
        struct Channel {
            channel: String,
        }
        Ok(self.get::<Channel>(&format!("/token/streamer-channel?kind={kind}")).await?.channel == "test")
    }
    pub async fn set_streamer_test_channel(&self, kind: &str, test: bool) -> Result<()> {
        self.tell("/token/set-streamer-channel", json!({ "kind": kind, "channel": if test { "test" } else { "release" } })).await
    }
    pub async fn capture(&self, kind: &str) -> Result<Capture> {
        self.post("/token/stream-capture-mode", json!({ "kind": kind })).await
    }
    pub async fn set_capture(&self, kind: &str, mode: &str) -> Result<()> {
        self.tell("/token/set-stream-capture-mode", json!({ "kind": kind, "mode": mode })).await
    }
    pub async fn set_webrtc(&self, enabled: bool) -> Result<()> {
        self.tell("/token/set-rustshine-webrtc-enabled", json!({ "enabled": enabled })).await
    }
    pub async fn set_webtransport(&self, enabled: bool) -> Result<()> {
        self.tell("/token/set-rustshine-webtransport-enabled", json!({ "enabled": enabled })).await
    }
    pub async fn streamer_auto_update(&self) -> Result<bool> {
        self.is("/token/streamer-auto-update").await
    }
    pub async fn set_streamer_auto_update(&self, on: bool) -> Result<()> {
        self.tell("/token/streamer-auto-update", json!({ "value": on })).await
    }
    /// Not to be offered this version again.
    pub async fn skip_streamer_update(&self, version: &str) -> Result<()> {
        self.tell("/token/snooze-streamer-update", json!({ "value": version })).await
    }
    pub async fn set_streamer_port(&self, port: u16) -> Result<Config> {
        self.post("/token/sunshine-port", json!({ "port": port })).await
    }
    pub async fn stream_host(&self) -> Result<String> {
        self.says("/token/sunshine-stream-host").await
    }
    pub async fn set_stream_address(&self, host: &str, port: u16) -> Result<Config> {
        self.post("/token/sunshine-stream-addr", json!({ "host": host, "stream_port": port })).await
    }
    /// The user and the password of the streamer's own web page.
    pub async fn web_login(&self) -> Result<(String, String)> {
        #[derive(Deserialize)]
        struct Login {
            user: String,
            pass: String,
        }
        self.get::<Login>("/token/admin-credentials").await.map(|l| (l.user, l.pass))
    }
    pub async fn apps(&self) -> Result<Vec<HostApp>> {
        self.list("/token/apps").await
    }
    /// True if they apply only after the running stream.
    pub async fn set_apps(&self, apps: &[HostApp]) -> Result<bool> {
        #[derive(Deserialize)]
        struct Saved {
            pending: bool,
        }
        Ok(self.post::<Saved>("/token/apps", json!(apps)).await?.pending)
    }

    // Graphics.

    pub async fn gpus(&self) -> Result<Vec<Gpu>> {
        self.list("/token/gpus").await
    }
    pub async fn power_mode_supported(&self) -> Result<bool> {
        self.is("/token/nvidia-power-prefs-supported").await
    }
    pub async fn power_mode(&self) -> Result<String> {
        self.says("/token/nvidia-power-mode").await
    }
    pub async fn set_power_mode(&self, mode: &str) -> Result<()> {
        self.tell("/token/nvidia-power-mode", json!({ "value": mode })).await
    }
    pub async fn two_pass(&self) -> Result<bool> {
        self.is("/token/nvenc-two-pass").await
    }
    pub async fn set_two_pass(&self, on: bool) -> Result<()> {
        self.tell("/token/nvenc-two-pass", json!({ "value": on })).await
    }

    // Who may connect.

    pub async fn guests_waiting(&self) -> Result<Vec<Guest>> {
        self.list("/token/guest-pending").await
    }
    pub async fn decide(&self, share: &str, allow: bool) -> Result<()> {
        self.tell("/token/guest-decide", json!({ "share_id": share, "allow": allow })).await
    }
    pub async fn guests(&self) -> Result<Vec<Guest>> {
        self.list("/token/access/active").await
    }
    pub async fn shares(&self) -> Result<Vec<Share>> {
        self.list("/token/access/list").await
    }
    pub async fn budget(&self) -> Result<Budget> {
        self.get("/token/access/budget").await
    }
    /// Gives the new token. `seconds` of 0 is for ever.
    pub async fn create_share(&self, pin: &str, label: &str, policy: &Policy, seconds: i64, consent: bool) -> Result<String> {
        #[derive(Deserialize)]
        struct Created {
            token: String,
        }
        let body = json!({ "admin_pin": pin, "label": label, "policy": policy, "expires_in_sec": seconds, "require_consent": consent });
        Ok(self.post::<Created>("/token/access/create", body).await?.token)
    }
    pub async fn change_share(&self, pin: &str, share: &Share) -> Result<()> {
        let body = json!({
            "admin_pin": pin, "id": share.id, "label": share.label, "policy": share.rights(),
            "require_consent": share.require_consent, "expires_at": share.expires_at,
        });
        self.post::<Share>("/token/access/update", body).await.map(drop)
    }
    pub async fn revoke_share(&self, pin: &str, id: &str) -> Result<()> {
        self.tell("/token/access/revoke", json!({ "admin_pin": pin, "id": id })).await
    }
    pub async fn delete_share(&self, pin: &str, id: &str) -> Result<()> {
        self.tell("/token/access/delete", json!({ "admin_pin": pin, "id": id })).await
    }
    pub async fn disconnect_guest(&self, pin: &str, share: &str) -> Result<()> {
        self.tell("/token/access/kick", json!({ "admin_pin": pin, "id": share })).await
    }
    pub async fn security(&self) -> Result<Security> {
        self.get("/token/security/status").await
    }
    pub async fn check_pin(&self, pin: &str) -> Result<bool> {
        Ok(self.post::<Is<bool>>("/token/security/verify-pin", json!({ "value": pin })).await?.value)
    }
    /// An empty new PIN takes it away.
    pub async fn set_pin(&self, current: &str, new: &str) -> Result<()> {
        self.tell("/token/security/set-pin", json!({ "current_pin": current, "new_pin": new })).await
    }
    pub async fn set_security(&self, pin: &str, always_require: bool, disable_master_remote: bool) -> Result<()> {
        self.tell("/token/security/options", json!({ "admin_pin": pin, "always_require_pin": always_require, "disable_master_key_remote": disable_master_remote })).await
    }
    pub async fn moonlight_clients(&self) -> Result<Vec<Moonlight>> {
        self.list("/token/clients").await
    }
    pub async fn unpair(&self, uuid: &str) -> Result<()> {
        self.tell("/token/unpair", json!({ "unique_id": uuid })).await
    }
    pub async fn moonlight_pin(&self, pin: &str) -> Result<()> {
        self.tell("/token/pin", json!({ "pin": pin })).await
    }
    pub async fn window_locked(&self) -> Result<bool> {
        self.is("/token/remote-window-lock").await
    }
    pub async fn lock_window(&self, on: bool) -> Result<()> {
        self.tell("/token/remote-window-lock", json!({ "value": on })).await
    }

    // The system.

    pub async fn permissions(&self) -> Permissions {
        // Older engines do not know all of them.
        let of = async |what: &str| self.get::<Is<Option<bool>>>(&format!("/perms/{what}")).await.ok().and_then(|is| is.value);
        let (input, screen, priority, virtual_display, one_picture, firewall) = tokio::join!(of("accessibility"), of("screen-recording"), of("priority"), of("virtual-display"), of("one-picture"), of("firewall"));
        Permissions { input: input.unwrap_or(false), screen: screen.unwrap_or(false), priority, virtual_display, one_picture, firewall }
    }
    /// `what` is `accessibility`, `screen-recording`, `priority`,
    /// `virtual-display`, `one-picture` or `firewall`.
    pub async fn request_permission(&self, what: &str) -> Result<bool> {
        Ok(self.post::<Is<bool>>(&format!("/perms/request-{what}"), json!({})).await?.value)
    }
    /// Linux: the streamer may read the screen straight from the graphics card.
    pub async fn direct_capture_granted(&self) -> Result<bool> {
        self.is("/token/kms-granted").await
    }
    pub async fn request_direct_capture(&self) -> Result<bool> {
        Ok(self.post::<Is<bool>>("/token/request-kms", json!({})).await?.value)
    }
    /// macOS: AirDrop's network, which takes Wi-Fi time from the stream, can
    /// be off meanwhile. `None` where there is no such network.
    pub async fn awdl_off(&self) -> Result<Option<bool>> {
        Ok(if self.is("/token/awdl-disable-supported").await? { Some(self.is("/token/awdl-disable-enabled").await?) } else { None })
    }
    pub async fn set_awdl_off(&self, off: bool) -> Result<()> {
        self.tell("/token/awdl-disable-enabled", json!({ "value": off })).await
    }
    pub async fn usb(&self) -> Result<Usb> {
        self.get("/token/usb-driver-status").await
    }
    pub async fn enable_usb(&self) -> Result<()> {
        self.tell("/token/enable-usb-broker", json!({})).await
    }
    pub async fn install_usb_driver(&self) -> Result<()> {
        self.tell("/token/install-usb-driver", json!({})).await
    }
    pub async fn grant_usb(&self) -> Result<()> {
        self.tell("/token/grant-usb-attach", json!({})).await
    }

    // Tailscale.

    pub async fn tailscale(&self) -> Result<Tailscale> {
        self.get("/ts/status").await
    }
    /// The page to sign in at; empty if nothing is left to do.
    pub async fn tailscale_sign_in(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct Page {
            url: String,
        }
        Ok(self.post::<Page>("/ts/login", json!({})).await?.url)
    }
    pub async fn tailscale_sign_out(&self) -> Result<()> {
        self.tell("/ts/logout", json!({})).await
    }
    pub async fn set_control_server(&self, url: &str) -> Result<Config> {
        self.post("/token/tailscale-control-url", json!({ "url": url })).await
    }

    // Account and license.

    pub async fn account(&self) -> Result<Account> {
        self.get("/token/account-status").await
    }
    pub async fn sign_in(&self) -> Result<String> {
        Ok(self.post::<Is<String>>("/token/start-account-login", json!({})).await?.value)
    }
    pub async fn cancel_sign_in(&self) -> Result<()> {
        self.tell("/token/cancel-account-login", json!({})).await
    }
    pub async fn sign_out(&self) -> Result<()> {
        self.tell("/token/logout-account", json!({})).await
    }
    pub async fn refresh_licenses(&self) -> Result<()> {
        self.tell("/token/refresh-account-licenses", json!({})).await
    }
    /// Moves a license from another computer here.
    pub async fn move_license(&self, identifier: &str) -> Result<()> {
        self.tell("/token/rebind-license", json!({ "old_identifier": identifier })).await
    }
    /// The page to pay at.
    pub async fn buy(&self, tier: &str) -> Result<String> {
        Ok(self.post::<Is<String>>("/token/start-purchase", json!({ "value": tier })).await?.value)
    }
    pub async fn cancel_purchase(&self) -> Result<()> {
        self.tell("/token/cancel-purchase", json!({})).await
    }
    pub async fn forget_license(&self) -> Result<()> {
        self.tell("/token/clear-license", json!({})).await
    }

    // The agent itself.

    pub async fn test_channel(&self) -> Result<bool> {
        #[derive(Deserialize)]
        struct Channel {
            test: bool,
        }
        Ok(self.get::<Channel>("/agent-update/channel").await?.test)
    }
    pub async fn set_test_channel(&self, test: bool) -> Result<()> {
        self.tell("/agent-update/channel", json!({ "test": test })).await
    }
    /// A newer version, if there is one.
    pub async fn check_update(&self) -> Result<Option<String>> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Found {
            version: String,
            error: String,
        }
        let found: Found = self.post("/agent-update/check", json!({})).await?;
        if !found.error.is_empty() {
            return Err(Error::Refused(found.error));
        }
        Ok(Some(found.version).filter(|v| !v.is_empty()))
    }
    pub async fn install_update(&self) -> Result<()> {
        self.tell("/agent-update/install", json!({})).await
    }
    pub async fn update_status(&self) -> Result<AgentUpdate> {
        self.get("/agent-update/status").await
    }
    pub async fn releases(&self) -> Result<Vec<Release>> {
        self.call::<Option<Vec<Release>>>(Method::GET, "/agent-update/releases", None, PATIENT).await.map(Option::unwrap_or_default)
    }
    /// What is new, the newest version first.
    pub async fn news(&self) -> Result<Vec<News>> {
        self.call::<Option<Vec<News>>>(Method::GET, "/agent-update/news", None, PATIENT).await.map(Option::unwrap_or_default)
    }
    pub async fn install_release(&self, tag: &str) -> Result<()> {
        self.tell("/agent-update/install-tag", json!({ "tag": tag })).await
    }
}

/// The pairing link, which the engine gives only to this computer.
pub async fn pairing_link(port: u16) -> Result<String> {
    #[derive(Deserialize)]
    struct Answer {
        data: Link,
    }
    #[derive(Deserialize)]
    struct Link {
        link: String,
    }
    let request = Request::get("/api/auth/qr/link").header("host", "127.0.0.1").body(Full::default()).map_err(|_| Error::Unknown)?;
    let (status, body) = timeout(QUICK, async {
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.map_err(Error::Unreachable)?;
        exchange(Box::new(stream), request).await
    })
    .await
    .map_err(|_| Error::TimedOut)??;
    if !status.is_success() {
        return Err(Error::Unknown);
    }
    serde_json::from_slice::<Answer>(&body).map(|a| a.data.link).map_err(|_| Error::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;

    #[tokio::test]
    async fn asks_and_changes_the_engine() {
        let fake = Fake::start("asks");
        let admin = Admin::new(fake.path().to_owned());
        assert_eq!(admin.config().await.unwrap().http_port, 18080);
        assert!(admin.guests().await.unwrap().is_empty());
        let token = admin.create_share("", "Anna", &Policy::viewer(), 3600, true).await.unwrap();
        assert!(token.starts_with("usbloc1."));
        let shares = admin.shares().await.unwrap();
        assert_eq!((shares[0].name(), shares[0].rights()), ("Anna", Policy::viewer()));
        admin.lock_window(true).await.unwrap();
        assert!(admin.window_locked().await.unwrap());
        // Several at once, as the window asks.
        let (a, b, c) = tokio::join!(admin.usb(), admin.entitlement(), admin.tailscale());
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
    }

    #[tokio::test]
    async fn repeats_the_engine_when_it_refuses() {
        let fake = Fake::start("refuses");
        let admin = Admin::new(fake.path().to_owned());
        let error = admin.moonlight_pin("12").await.unwrap_err();
        assert!(matches!(&error, Error::Refused(why) if why.contains("PIN")), "{error}");
    }

    #[tokio::test(start_paused = true)]
    async fn downloads_its_own_streamer_before_choosing_it() {
        let fake = Fake::start("downloads");
        let admin = Admin::new(fake.path().to_owned());
        fake.set("/token/entitlement-status", json!({ "active_backend": "sunshine", "last_error": "no space left" }));
        let error = admin.choose_streamer("rustshine").await.unwrap_err();
        assert!(error.to_string().contains("no space"));
        fake.set("/token/entitlement-status", json!({ "active_backend": "sunshine", "rustshine_staged": true }));
        admin.choose_streamer("rustshine").await.unwrap();
        assert_eq!(fake.get("/token/set-stream-backend").unwrap()["kind"], "rustshine");
    }

    #[tokio::test]
    async fn says_that_there_is_no_engine() {
        let admin = Admin::new(crate::fake::path("nobody"));
        assert!(matches!(admin.config().await, Err(Error::Unreachable(_))));
    }
}
