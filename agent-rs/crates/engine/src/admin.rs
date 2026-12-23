//! Answers the agent's window, on this computer only: a named pipe on
//! Windows, a socket elsewhere.

use std::{fmt::Display, io, path::{Path, PathBuf}, sync::Arc};

use axum::{Json, Router, body::Bytes, extract::{Query, Request, State}, http::StatusCode, middleware::{self, Next}, response::{IntoResponse, Response}, routing::{get, post}};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use usbridge_agent_admin::types::{HostApp, Policy};
use usbridge_agent_host::{usbip, wifi};

use crate::{Engine, config::POWER_MODES, engine::EngineError, serve, streamer::kind::Kind};

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

fn parse<T: DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body).map_err(|error| refuse(StatusCode::BAD_REQUEST, &error.to_string()))
}

/// Files and PINs take their time, so they have threads of their own.
async fn work<T: Serialize + Send + 'static>(engine: Arc<Engine>, work: impl FnOnce(&Engine) -> Result<T, EngineError> + Send + 'static) -> Result<Response, Response> {
    let done = tokio::task::spawn_blocking(move || work(&engine)).await;
    match done.map_err(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR, "the agent's engine made a mistake"))? {
        Ok(answer) => Ok(Json(answer).into_response()),
        Err(error) => Err(refuse(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())),
    }
}

/// The same for what waits rather than works.
fn told<T: Serialize>(result: Result<T, impl Display>) -> Result<Response, Response> {
    result.map(|answer| Json(answer).into_response()).map_err(|error| refuse(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()))
}

/// What calls that only do something give back.
#[derive(Serialize)]
struct Done {}

fn done<E>(result: Result<(), E>) -> Result<Done, E> {
    result.map(|()| Done {})
}

pub fn router(engine: Arc<Engine>) -> Router {
    Router::new()
        .merge(machine())
        .merge(access())
        .merge(streamer())
        .merge(account())
        .merge(usb())
        .merge(permits())
        .merge(renewal())
        .fallback(async || refuse(StatusCode::NOT_IMPLEMENTED, "This engine cannot do that yet."))
        // A window that closes must not leave a streamer half exchanged.
        .layer(middleware::from_fn(async |request: Request, next: Next| {
            tokio::spawn(next.run(request)).await.unwrap_or_else(|_| refuse(StatusCode::INTERNAL_SERVER_ERROR, "the agent's engine made a mistake"))
        }))
        .with_state(engine)
}

type Routes = Router<Arc<Engine>>;
type Engined = State<Arc<Engine>>;

fn machine() -> Routes {
    #[derive(Deserialize)]
    struct Address {
        host: String,
        port: u16,
    }
    #[derive(Deserialize)]
    struct Secure {
        port: u16,
        enabled: bool,
    }
    #[derive(Deserialize)]
    struct Server {
        url: String,
    }
    #[derive(Deserialize)]
    struct Switch {
        value: bool,
    }
    Router::new()
        .route("/ping", get(async || Json(json!({}))))
        .route("/config", get(async |State(e): Engined| Json(e.config().for_window())))
        .route("/token/regenerate-master-key", post(async |State(e): Engined| told(e.regenerate_key().await.map(|c| c.for_window()))))
        .route("/token/listen-addr", post(async |State(e): Engined, body: Bytes| {
            let Address { host, port } = parse(&body)?;
            work(e, move |e| Ok(e.listen_on(&host, port)?.for_window())).await
        }))
        .route("/token/tls-addr", post(async |State(e): Engined, body: Bytes| {
            let Secure { port, enabled } = parse(&body)?;
            work(e, move |e| Ok(e.listen_securely(port, enabled)?.for_window())).await
        }))
        .route("/token/cert-status", get(async |State(e): Engined| Json(e.certificate())))
        .route("/token/tailscale-control-url", post(async |State(e): Engined, body: Bytes| {
            let Server { url } = parse(&body)?;
            work(e, move |e| Ok(e.set_control_server(&url)?.for_window())).await
        }))
        .route("/ts/status", get(async |State(e): Engined| Json(e.tailnet.shown())))
        .route("/ts/login", post(async |State(e): Engined| told(e.sign_in_to_tailnet().await.map(|url| json!({ "url": url })))))
        .route("/ts/logout", post(async |State(e): Engined| told(done(e.sign_out_of_tailnet().await))))
        .route("/token/remote-window-lock", get(async |State(e): Engined| Json(json!({ "value": e.config().window_lock() }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            work(e, move |e| done(e.change(|c| c.remote_window_lock = Some(value)).map(drop))).await
        }))
        .route("/token/send-sas", post(async || told(done(usbridge_agent_host::service::ask_for_attention()))))
        .route("/engine/relinquish", post(async |State(e): Engined| {
            e.stop();
            Json(json!({}))
        }))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Stream {
    value: String,
    kind: String,
    mode: String,
    channel: String,
    enabled: bool,
    host: String,
    port: u16,
    stream_port: u16,
    pin: String,
    unique_id: String,
}

fn streamer() -> Routes {
    #[derive(Deserialize)]
    struct Switch {
        value: bool,
    }
    Router::new()
        .route("/token/streamer-name", get(async |State(e): Engined| Json(json!({ "value": e.streamer.name() }))))
        .route("/token/streamer-running", get(async |State(e): Engined| Json(json!({ "value": e.streamer.running() }))))
        .route("/token/session-active", get(async |State(e): Engined| Json(json!({ "value": e.streamer.in_session() }))))
        .route("/token/entitlement-status", get(async |State(e): Engined| Json(e.streamers())))
        .route("/token/restart-sunshine", post(async |State(e): Engined| told(done(e.restart_streamer().await))))
        .route("/token/set-stream-backend", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.switch_streamer(&to.kind).await))
        }))
        .route("/token/clients", get(async |State(e): Engined| Json(e.streamer.clients().await)))
        .route("/token/unpair", post(async |State(e): Engined, body: Bytes| {
            let who: Stream = parse(&body)?;
            told(done(e.streamer.unpair(&who.unique_id).await))
        }))
        .route("/token/pin", post(async |State(e): Engined, body: Bytes| {
            let who: Stream = parse(&body)?;
            told(done(e.streamer.submit_pin(who.pin.trim()).await))
        }))
        .route("/token/admin-credentials", get(async |State(e): Engined| {
            let (user, pass) = e.streamer.login();
            Json(json!({ "user": user, "pass": pass }))
        }))
        .route("/token/apps", get(async |State(e): Engined| told(e.streamer.apps())).post(async |State(e): Engined, body: Bytes| {
            let list: Vec<HostApp> = parse(&body)?;
            told(e.streamer.set_apps(list).map(|pending| json!({ "pending": pending })))
        }))
        .route("/token/sunshine-port", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(e.streamer_port(to.port).await.map(|c| c.for_window()))
        }))
        .route("/token/sunshine-stream-host", get(async |State(e): Engined| Json(json!({ "value": e.streamer.setting("external_ip") }))))
        .route("/token/sunshine-stream-addr", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(e.streamer_address(&to.host, to.stream_port).await.map(|c| c.for_window()))
        }))
        .route("/token/set-rustshine-webrtc-enabled", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.change_streamer(|c| c.rustshine_webrtc_disabled = !to.enabled).await.map(drop)))
        }))
        .route("/token/set-rustshine-webtransport-enabled", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.change_streamer(|c| c.rustshine_webtransport_disabled = !to.enabled).await.map(drop)))
        }))
        .route("/token/streamer-auto-update", get(async |State(e): Engined| Json(json!({ "value": e.config().auto_update() }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            told(done(e.set_auto_update(value)))
        }))
        .route("/token/streamer-channel", get(async |State(e): Engined, Query(of): Query<Stream>| Json(json!({ "channel": e.channel(&of.kind) }))))
        .route("/token/set-streamer-channel", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.set_channel(&to.kind, &to.channel)))
        }))
        .route("/token/stream-capture-mode", post(async |State(e): Engined, body: Bytes| {
            let of: Stream = parse(&body)?;
            told(e.capture(&of.kind))
        }))
        .route("/token/set-stream-capture-mode", post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            told(done(e.set_capture(&to.kind, &to.mode).await))
        }))
        .route("/token/nvenc-two-pass", get(async |State(e): Engined| Json(json!({ "value": e.config().two_pass() }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            told(done(e.change_streamer(|c| c.nvenc_two_pass = Some(value)).await.map(drop)))
        }))
        .route("/token/nvidia-power-mode", get(async |State(e): Engined| Json(json!({ "value": e.config().power_mode() }))).post(async |State(e): Engined, body: Bytes| {
            let to: Stream = parse(&body)?;
            if !POWER_MODES.contains(&to.value.as_str()) {
                return Err(refuse(StatusCode::BAD_REQUEST, "there is no such power mode"));
            }
            told(done(e.change_streamer(|c| c.nvidia_power_mode = to.value).await.map(drop)))
        }))
}

/// What takes long goes on after the answer: the window asks how it goes.
fn account() -> Routes {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct What {
        value: String,
        old_identifier: String,
    }
    let updates = Kind::ALL.into_iter().fold(Router::new(), |routes: Routes, kind| {
        routes.route(&format!("/token/check-{}-update", kind.id()), post(async move |State(e): Engined| {
            e.update_streamer(kind);
            Json(Done {})
        }))
    });
    updates
        .route("/token/download-rustshine", post(async |State(e): Engined| {
            e.download_streamer(Kind::Usbridge);
            Json(Done {})
        }))
        .route("/token/snooze-streamer-update", post(async |State(e): Engined, body: Bytes| {
            let version: What = parse(&body)?;
            told(done(e.snooze_update(&version.value)))
        }))
        .route("/token/start-purchase", post(async |State(e): Engined, body: Bytes| {
            let tier: What = parse(&body)?;
            told(e.buy(&tier.value).await.map(|page| json!({ "value": page })))
        }))
        .route("/token/cancel-purchase", post(async |State(e): Engined| {
            e.stop_buying();
            Json(Done {})
        }))
        .route("/token/clear-license", post(async |State(e): Engined| told(done(e.forget_license()))))
        .route("/token/account-status", get(async |State(e): Engined| Json(e.account())))
        .route("/token/start-account-login", post(async |State(e): Engined| told(e.sign_in().await.map(|page| json!({ "value": page })))))
        .route("/token/cancel-account-login", post(async |State(e): Engined| {
            e.stop_signing_in();
            Json(Done {})
        }))
        .route("/token/logout-account", post(async |State(e): Engined| told(done(e.sign_out()))))
        .route("/token/refresh-account-licenses", post(async |State(e): Engined| {
            e.load_licenses().await;
            Json(Done {})
        }))
        .route("/token/rebind-license", post(async |State(e): Engined, body: Bytes| {
            let from: What = parse(&body)?;
            told(done(e.move_license_here(&from.old_identifier).await))
        }))
}

/// The user has to answer the system for some of it; the window asks how it
/// goes.
fn usb() -> Routes {
    fn later(what: &'static str, work: impl Future<Output = io::Result<()>> + Send + 'static) -> Json<Done> {
        tokio::spawn(async move {
            if let Err(error) = work.await {
                tracing::warn!(target: "usb", %error, "{what}");
            }
        });
        Json(Done {})
    }
    Router::new()
        .route("/token/usb-driver-status", get(async |State(e): Engined| Json(e.usb_state().await)))
        .route("/token/enable-usb-broker", post(async |State(e): Engined| told(done(e.enable_usb()))))
        .route("/token/install-usb-driver", post(async |State(e): Engined| later("the USB driver is not installed", async move { e.install_usb_driver().await })))
        .route("/token/grant-usb-attach", post(async || {
            later("USB devices still need a password", async { tokio::task::spawn_blocking(usbip::allow_attach).await.map_err(io::Error::other)? })
        }))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Change {
    admin_pin: String,
    id: String,
    label: String,
    policy: Policy,
    expires_in_sec: i64,
    expires_at: i64,
    require_consent: bool,
}

fn access() -> Routes {
    #[derive(Deserialize)]
    struct Decision {
        share_id: String,
        allow: bool,
    }
    #[derive(Deserialize)]
    struct Text {
        value: String,
    }
    #[derive(Deserialize)]
    struct NewPin {
        current_pin: String,
        new_pin: String,
    }
    #[derive(Deserialize)]
    struct Options {
        admin_pin: String,
        always_require_pin: bool,
        disable_master_key_remote: bool,
    }
    Router::new()
        .route("/token/guest-pending", get(async |State(e): Engined| Json(e.access.waiting())))
        .route("/token/guest-decide", post(async |State(e): Engined, body: Bytes| {
            let Decision { share_id, allow } = parse(&body)?;
            if e.access.decide(&share_id, allow) { Ok(Json(json!({}))) } else { Err(refuse(StatusCode::CONFLICT, "nobody is waiting for an answer")) }
        }))
        .route("/token/access/list", get(async |State(e): Engined| Json(e.access.list())))
        .route("/token/access/active", get(async |State(e): Engined| Json(e.guests_here())))
        .route("/token/access/budget", get(async |State(e): Engined| Json(e.budget())))
        .route("/token/access/create", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| {
                let share = e.create_share(&c.admin_pin, &c.label, c.policy, c.expires_in_sec, c.require_consent)?;
                Ok(json!({ "token": share.token(), "share": share }))
            }).await
        }))
        .route("/token/access/update", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| e.update_share(&c.admin_pin, &c.id, &c.label, c.policy, c.require_consent, c.expires_at)).await
        }))
        .route("/token/access/revoke", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| done(e.revoke_share(&c.admin_pin, &c.id))).await
        }))
        .route("/token/access/delete", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| done(e.delete_share(&c.admin_pin, &c.id))).await
        }))
        .route("/token/access/kick", post(async |State(e): Engined, body: Bytes| {
            let c: Change = parse(&body)?;
            work(e, move |e| done(e.kick(&c.admin_pin, &c.id))).await
        }))
        .route("/token/security/status", get(async |State(e): Engined| Json(e.security())))
        .route("/token/security/verify-pin", post(async |State(e): Engined, body: Bytes| {
            let Text { value } = parse(&body)?;
            work(e, move |e| Ok(json!({ "value": e.pin_matches(&value) }))).await
        }))
        .route("/token/security/set-pin", post(async |State(e): Engined, body: Bytes| {
            let NewPin { current_pin, new_pin } = parse(&body)?;
            work(e, move |e| done(e.set_pin(&current_pin, &new_pin))).await
        }))
        .route("/token/security/options", post(async |State(e): Engined, body: Bytes| {
            let o: Options = parse(&body)?;
            work(e, move |e| done(e.set_security(&o.admin_pin, o.always_require_pin, o.disable_master_key_remote))).await
        }))
}

/// What the system has to allow. The answer to a request comes when the user
/// has decided.
fn permits() -> Routes {
    #[derive(Deserialize)]
    struct Switch {
        value: bool,
    }
    let known = ["accessibility", "screen-recording", "priority", "virtual-display", "one-picture", "firewall"];
    known.into_iter().fold(Router::new(), |routes: Routes, name| {
        routes
            .route(&format!("/perms/{name}"), get(async move |State(e): Engined| {
                let permit = e.permit(name).expect("it is known");
                Json(json!({ "value": e.holds(permit).await }))
            }))
            .route(&format!("/perms/request-{name}"), post(async move |State(e): Engined| {
                let permit = e.permit(name).expect("it is known");
                told(e.ask_for(permit).await.map(|now| json!({ "value": now })))
            }))
    })
        .route("/token/kms-granted", get(async |State(e): Engined| Json(json!({ "value": e.captures_directly().await }))))
        .route("/token/request-kms", post(async |State(e): Engined| {
            let Some(permit) = e.permit("direct-capture") else { return Err(refuse(StatusCode::CONFLICT, "this streamer does not read the graphics card")) };
            told(e.ask_for(permit).await.map(|now| json!({ "value": now })))
        }))
        .route("/token/awdl-disable-supported", get(async || Json(json!({ "value": wifi::IS_THERE }))))
        .route("/token/awdl-disable-enabled", get(async |State(e): Engined| Json(json!({ "value": e.config().disable_awdl_during_streaming }))).post(async |State(e): Engined, body: Bytes| {
            let Switch { value } = parse(&body)?;
            told(done(e.keep_wifi_quiet(value).await))
        }))
        .route("/token/gpus", get(async |State(e): Engined| Json(e.gpus().await)))
        .route("/token/nvidia-power-prefs-supported", get(async || Json(json!({ "value": cfg!(not(target_os = "macos")) }))))
        // Names under device.usbridge.io are given to nobody.
        .route("/token/device-hostname", get(async || Json(json!({ "value": "" }))))
}

/// The agent itself.
fn renewal() -> Routes {
    #[derive(Deserialize)]
    struct Channel {
        test: bool,
    }
    #[derive(Deserialize)]
    struct Chosen {
        tag: String,
    }
    Router::new()
        .route("/agent-update/channel", get(async |State(e): Engined| Json(json!({ "test": e.renewal.tests() }))).post(async |State(e): Engined, body: Bytes| {
            let Channel { test } = parse(&body)?;
            told(done(e.renewal.set_tests(test)))
        }))
        .route("/agent-update/check", post(async |State(e): Engined| Json(match e.look_for_agent().await {
            Ok(version) => json!({ "version": version.unwrap_or_default() }),
            Err(error) => json!({ "error": error.to_string() }),
        })))
        .route("/agent-update/install", post(async |State(e): Engined| told(done(e.install_agent()))))
        .route("/agent-update/releases", get(async |State(e): Engined| told(e.agent_releases().await)))
        .route("/agent-update/install-tag", post(async |State(e): Engined, body: Bytes| {
            let Chosen { tag } = parse(&body)?;
            told(done(e.install_agent_release(&tag).await))
        }))
        .route("/agent-update/news", get(async |State(e): Engined| Json(e.news().await)))
        .route("/agent-update/status", get(async |State(e): Engined| Json(e.renewal.state())))
}

pub struct Server {
    listener: platform::Listener,
    path: PathBuf,
}

impl Server {
    pub fn bind(path: &Path) -> io::Result<Self> {
        Ok(Self { listener: platform::listen(path)?, path: path.to_owned() })
    }

    pub async fn run(mut self, router: Router) {
        loop {
            match platform::accept(&mut self.listener, &self.path).await {
                Ok(stream) => drop(tokio::spawn(serve::connection(stream, router.clone(), None))),
                Err(error) => {
                    tracing::warn!(target: "admin", %error, "the window could not be answered");
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::{io, path::Path, ptr};

    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    use windows_sys::{Win32::{Foundation::LocalFree, Security::{Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1}, SECURITY_ATTRIBUTES}}, w};

    pub type Listener = NamedPipeServer;

    fn create(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
        let mut attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: ptr::null_mut(), bInheritHandle: 0 };
        // The system, administrators, and whoever sits at the computer: the
        // engine may be a service while the window is the user's.
        // SAFETY: the text ends with zero and the result has a valid place.
        let made = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)"), SDDL_REVISION_1, &raw mut attributes.lpSecurityDescriptor, ptr::null_mut()) };
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the attributes are whole and live until after the call.
        let pipe = unsafe { ServerOptions::new().first_pipe_instance(first).create_with_security_attributes_raw(path, (&raw mut attributes).cast()) };
        // SAFETY: the system made it for us to free.
        unsafe { LocalFree(attributes.lpSecurityDescriptor) };
        pipe
    }

    pub fn listen(path: &Path) -> io::Result<Listener> {
        create(path, true)
    }

    /// There is always a free end for the next caller.
    pub async fn accept(listener: &mut Listener, path: &Path) -> io::Result<NamedPipeServer> {
        if let Err(error) = listener.connect().await {
            *listener = create(path, false)?;
            return Err(error);
        }
        let next = create(path, false)?;
        Ok(std::mem::replace(listener, next))
    }
}

#[cfg(unix)]
mod platform {
    use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};

    use tokio::net::{UnixListener, UnixStream};

    pub type Listener = UnixListener;

    pub fn listen(path: &Path) -> io::Result<Listener> {
        // Left by an engine that was killed; a running one holds the lock.
        let _ = fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    pub async fn accept(listener: &mut Listener, _path: &Path) -> io::Result<UnixStream> {
        listener.accept().await.map(|(stream, _)| stream)
    }
}

#[cfg(test)]
mod tests {
    use usbridge_agent_admin::{Admin, Error};

    use super::*;
    use crate::engine::tests::engine;

    async fn start(folder: &Path, name: &str) -> (Arc<Engine>, Admin) {
        let engine = engine(folder);
        let socket = if cfg!(windows) { format!(r"\\.\pipe\usbridge-engine-test-{}-{name}", std::process::id()).into() } else { folder.join("admin.sock") };
        tokio::spawn({
            let (engine, socket) = (engine.clone(), socket.clone());
            async move { engine.run(&socket).await }
        });
        engine.bound().wait_for(Option::is_some).await.unwrap();
        (engine, Admin::new(socket))
    }

    #[tokio::test]
    async fn the_window_gives_and_takes_access() {
        let folder = tempfile::tempdir().unwrap();
        let (engine, admin) = start(folder.path(), "access").await;
        assert_eq!(admin.config().await.unwrap().master_key, engine.config().master_key);
        admin.set_pin("", "2580").await.unwrap();
        admin.set_security("2580", true, false).await.unwrap();
        let refused = admin.create_share("", "Anna", &Policy::viewer(), 3600, true).await;
        assert!(matches!(refused, Err(Error::Refused(why)) if why.contains("PIN")));
        let token = admin.create_share("2580", "Anna", &Policy::viewer(), 3600, true).await.unwrap();
        let mut share = admin.shares().await.unwrap().remove(0);
        assert_eq!(share.token().unwrap(), token);
        share.label = "Anna B.".into();
        admin.change_share("2580", &share).await.unwrap();
        engine.access.hello(&(&share).into());
        assert_eq!(admin.guests_waiting().await.unwrap()[0].state, "pending");
        admin.decide(&share.id, true).await.unwrap();
        assert!(admin.decide(&share.id, true).await.is_err());
        assert_eq!(admin.guests().await.unwrap().len(), 1);
        assert_eq!(admin.budget().await.unwrap().used, 1);
        admin.delete_share("2580", &share.id).await.unwrap();
        assert!(admin.shares().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn every_page_of_the_window_gets_an_answer() {
        let folder = tempfile::tempdir().unwrap();
        let (_engine, admin) = start(folder.path(), "pages").await;
        let (a, b, c, d) = tokio::join!(admin.entitlement(), admin.usb(), admin.tailscale(), admin.account());
        assert!(a.is_ok() && b.is_ok() && c.is_ok() && d.is_ok());
        assert!(admin.certificate().await.is_ok() && admin.update_status().await.is_ok() && admin.apps().await.unwrap()[0].name == "Desktop");
        assert!(!admin.streamer_running().await.unwrap());
        admin.lock_window(true).await.unwrap();
        assert!(admin.window_locked().await.unwrap());
        for refused in [admin.restart_streamer().await, admin.set_capture("sunshine", "none").await, admin.moonlight_pin("1234").await] {
            assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
        }
    }

    #[tokio::test]
    async fn gives_way_to_another_engine() {
        let folder = tempfile::tempdir().unwrap();
        let engine = engine(folder.path());
        let socket: PathBuf = if cfg!(windows) { format!(r"\\.\pipe\usbridge-engine-test-{}-way", std::process::id()).into() } else { folder.path().join("admin.sock") };
        engine.stop();
        engine.run(&socket).await.unwrap();
        assert!(Engine::open(&folder.path().join("config.yaml")).is_ok());
    }
}
