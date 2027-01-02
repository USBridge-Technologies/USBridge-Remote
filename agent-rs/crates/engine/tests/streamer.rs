//! Runs the engine with a program that behaves like the USBridge Streamer:
//! this test itself, started under that name.

use std::{env, fs, io::Write, net::TcpListener, path::{Path, PathBuf}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering}}, time::Duration};

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use axum::{Json, Router, body::Bytes, extract::{State, WebSocketUpgrade, ws::{Message, WebSocket}}, http::{HeaderMap, StatusCode}, routing::{get, post}};
use base64::{Engine as _, prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD}};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio_rustls::TlsAcceptor;
use usbridge_agent_admin::{Admin, types::{HostApp, Policy}};
use usbridge_agent_host::screens::{Monitor, Stage as Screens};
use usbridge_agent_engine::{Desk, Engine, cloud::Sources, config::Config, hwid, net, streamer::kind::{Kind, Places}, usb::TextMode};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let after = |name: &str| args.iter().skip_while(|a| *a != name).nth(1).cloned();
    if let Some(at) = args.iter().position(|a| a == "--creds") {
        fs::write(after("--credentials-path").unwrap(), format!("{}:{}", args[at + 1], args[at + 2])).unwrap();
        return;
    }
    if args.first().is_some_and(|a| a == "bench-render") {
        assert_eq!(args[1..], ["-fps", "144", "-plate", "USBRIDGE"]);
        println!("0,0,1920,1080");
        return std::thread::sleep(Duration::from_secs(60));
    }
    if args.iter().any(|a| a == "--list-capture-devices") {
        return;
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    if let Some(control) = after("--control") {
        return runtime.block_on(play_broker(control, after("--secret").unwrap()));
    }
    match after("--http-port") {
        Some(port) => runtime.block_on(play(port.parse::<u16>().unwrap() + 1, after("--webrtc-port").unwrap().parse().unwrap(), after("--credentials-path").unwrap(), after("--state-dir").unwrap())),
        None if args.iter().any(|a| a == "--list") => {}
        None => {
            runtime.block_on(the_engine_looks_after_its_streamer());
            println!("test the_engine_looks_after_its_streamer ... ok");
            // Threads that wait for a program's output must not keep it here.
            runtime.shutdown_timeout(Duration::from_secs(1));
        }
    }
}

struct Stage {
    login: String,
    paired: PathBuf,
    streaming: AtomicBool,
}

async fn play(port: u16, signalling: u16, credentials: String, state: String) {
    // Here browsers would come.
    let offers = Router::new().route("/webrtc/offer", post(async |body: Bytes| Json(json!({ "sdp": format!("answer to {}", body.len()) }))));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", signalling)).await.unwrap();
    tokio::spawn(async move { axum_serve(listener, offers).await });
    let state = Path::new(&state);
    let stage = Arc::new(Stage {
        login: format!("Basic {}", BASE64_STANDARD.encode(fs::read(credentials).unwrap())),
        paired: state.join("trusted_clients.pem"),
        streaming: AtomicBool::new(false),
    });
    let router = Router::new()
        .route("/api/status", get(async |State(s): State<Arc<Stage>>, h: HeaderMap| s.answer(&h, json!({ "session_active": s.streaming.load(Ordering::Relaxed) }))))
        .route("/api/clients/list", get(async |State(s): State<Arc<Stage>>, h: HeaderMap| s.answer(&h, json!({ "named": [{ "uniqueid": "0123456789ABCDEF", "name": "Phone" }] }))))
        .route("/api/pin", post(async |State(s): State<Arc<Stage>>, h: HeaderMap, Json(body): Json<Value>| match body["pin"].as_str() {
            Some("1234") => {
                let pem = rcgen::generate_simple_self_signed(vec!["phone".into()]).unwrap().cert.pem();
                fs::write(&s.paired, fs::read_to_string(&s.paired).unwrap_or_default() + "# uniqueid:0123456789ABCDEF\n" + &pem).unwrap();
                s.answer(&h, json!({}))
            }
            Some("stream") => {
                s.streaming.store(true, Ordering::Relaxed);
                s.answer(&h, json!({}))
            }
            Some("crash") => std::process::exit(3),
            _ => Err((StatusCode::BAD_REQUEST, "bad pin".into())),
        }))
        .route("/api/clients/unpair", post(async |State(s): State<Arc<Stage>>, h: HeaderMap| s.answer(&h, json!({}))))
        .with_state(stage);

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let certificate = CertificateDer::from_pem_file(state.join("server_cert.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(state.join("server_key.pem")).unwrap();
    let tls = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![certificate], key).unwrap();
    let tls = TlsAcceptor::from(Arc::new(tls));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    println!("listening");
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let (tls, router) = (tls.clone(), router.clone());
        tokio::spawn(async move {
            let Ok(stream) = tls.accept(stream).await else { return };
            let service = hyper_util::service::TowerToHyperService::new(router);
            let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).await;
        });
    }
}

/// Tells its secret, and how it is to type.
async fn play_broker(control: String, secret: String) {
    let listener = tokio::net::TcpListener::bind(control).await.unwrap();
    let mut mode = Value::Null;
    loop {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut line = String::new();
        let _ = BufReader::new(&mut stream).read_line(&mut line).await;
        let Ok(asked) = serde_json::from_str::<Value>(&line) else { continue };
        if asked["cmd"] == "text_mode" {
            mode = asked["mode"].clone();
        }
        let answer = json!({ "ok": true, "sessions": [], "dongle": { "fw": secret, "error": mode.as_str().unwrap_or_default() } });
        let _ = stream.write_all(format!("{answer}\n").as_bytes()).await;
    }
}

impl Stage {
    fn answer(&self, headers: &HeaderMap, answer: Value) -> Result<Json<Value>, (StatusCode, String)> {
        if headers.get("authorization").is_some_and(|a| a.as_bytes() == self.login.as_bytes()) { Ok(Json(answer)) } else { Err((StatusCode::UNAUTHORIZED, String::new())) }
    }
}

async fn axum_serve(listener: tokio::net::TcpListener, router: Router) {
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let service = hyper_util::service::TowerToHyperService::new(router.clone());
        tokio::spawn(async move {
            let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).with_upgrades().await;
        });
    }
}

/// The USBridge server and GitHub in one.
struct Internet {
    key: Ed25519KeyPair,
    base: String,
    version: AtomicU32,
    tier: Mutex<&'static str>,
    archive: Vec<u8>,
    broker: Vec<u8>,
    sha256: String,
    relayed: Mutex<Vec<Value>>,
}

/// This program as a streamer for this computer.
fn packed(name: &str) -> Vec<u8> {
    let program = fs::read(env::current_exe().unwrap()).unwrap();
    if cfg!(windows) {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        zip.write_all(&program).unwrap();
        return zip.finish().unwrap().into_inner();
    }
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none()));
    let mut header = tar::Header::new_gnu();
    header.set_size(program.len() as u64);
    header.set_mode(0o755);
    tar.append_data(&mut header, name, &program[..]).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

impl Internet {
    async fn open() -> (Arc<Self>, Sources) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let archive = packed(&format!("usbridge-streamer{}", env::consts::EXE_SUFFIX));
        let broker = packed(&format!("usbridge-usb-broker{}", env::consts::EXE_SUFFIX));
        let net = Arc::new(Self { key: Ed25519KeyPair::generate().unwrap(), base: base.clone(), version: AtomicU32::new(3), tier: Mutex::new("free"), sha256: hex::encode(Sha256::digest(&archive)), archive, broker, relayed: Mutex::default() });
        let key = BASE64_STANDARD.encode(net.key.public_key());
        let sources = Sources { backend: base.clone(), backend_key: key.clone(), releases: format!("{base}/releases/"), release_list: format!("{base}/list"), release_key: key.clone(), streamer_key: key, ..Sources::none() };
        type Net = State<Arc<Internet>>;
        let router = Router::new()
            .route("/v1/desktop-license/refresh", post(async |State(n): Net, Json(body): Json<Value>| {
                assert_eq!(body["hw_id"], hwid::get());
                n.license()
            }))
            .route("/v1/download/rustshine", get(async |State(n): Net, h: HeaderMap| {
                assert!(h["authorization"].to_str().unwrap().starts_with("Bearer usbent1."));
                Json(json!({ "download_url": format!("{}/file", n.base), "sha256": n.sha256, "version": format!("v1.2.{}", n.version.load(Ordering::Relaxed)) }))
            }))
            .route("/v1/download/usb-broker", get(async |State(n): Net| Json(json!({ "download_url": format!("{}/broker", n.base), "sha256": hex::encode(Sha256::digest(&n.broker)) }))))
            .route("/broker", get(async |State(n): Net| n.broker.clone()))
            .route("/file", get(async |State(n): Net| n.archive.clone()))
            .route("/v1/desktop-billing/checkout", post(async || Json(json!({ "url": "https://pay.example/1" }))))
            .route("/v1/webrtc/turn-credentials", post(async || Json(json!({ "iceServers": { "urls": ["turn:a"], "username": "u", "credential": "c" }, "expires_in": 3600 }))))
            .route("/v1/account/login/start", post(async |Json(body): Json<Value>| {
                assert!(body["device_info"]["cores"].as_u64().unwrap() > 0);
                Json(json!({ "code": "a&b", "verification_url": "https://usbridge.example/login", "expires_in": 300 }))
            }))
            .route("/v1/account/login/poll", get(async |axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>| {
                assert_eq!(q["code"], "a&b");
                Json(json!({ "status": "complete", "email": "me@example.com", "account_token": "t0" }))
            }))
            .route("/manage/api/licenses", get(async || Json(json!({ "licenses": [{ "identifier": hwid::get().to_uppercase(), "status": "licensed", "tier": "pro" }, { "identifier": "other", "status": "licensed", "tier": "pro" }] }))))
            .route("/manage/api/rebind", post(async |Json(body): Json<Value>| if body["identifier"] == "other" { Ok(Json(json!({}))) } else { Err((StatusCode::CONFLICT, Json(json!({ "error": "moved too often" })))) }))
            // As the server's list of streamers, but signed by nobody.
            .route("/releases/latest/download/{file}", get(async || r#"{"app":"streamers-forks","version":"1","assets":{}}"#))
            .route("/v1/webrtc/signal-relay/connect", get(async |State(n): Net, up: WebSocketUpgrade| up.on_upgrade(async move |socket| n.relay(socket).await)))
            .with_state(net.clone());
        tokio::spawn(axum_serve(listener, router));
        (net, sources)
    }

    fn license(&self) -> Json<Value> {
        let tier = *self.tier.lock().unwrap();
        let payload = BASE64_URL_SAFE_NO_PAD.encode(json!({ "provider": "desktop-device", "sub": hwid::get(), "tier": tier, "iat": 1, "exp": 4_000_000_000i64 }).to_string());
        let signature = BASE64_URL_SAFE_NO_PAD.encode(self.key.sign(payload.as_bytes()));
        Json(json!({ "status": tier, "license": format!("usbent1.{payload}.{signature}"), "expires_in": 9 }))
    }

    async fn relay(&self, mut socket: WebSocket) {
        for (id, headers) in [("1", json!({ "X-Auth-Timestamp": "1" })), ("2", json!({ "X-Access-Token-Id": "nobody" }))] {
            socket.send(Message::text(json!({ "type": "offer", "request_id": id, "sdp": "hi", "headers": headers }).to_string())).await.unwrap();
        }
        while let Some(Ok(message)) = socket.recv().await {
            if let Message::Text(text) = message {
                self.relayed.lock().unwrap().push(serde_json::from_str(&text).unwrap());
            }
        }
    }
}

/// One that the agent takes, too: it needs some above.
fn free_port() -> u16 {
    std::iter::repeat_with(|| TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()).find(|p| *p <= 65500).unwrap()
}

async fn until(what: &str, check: impl AsyncFn() -> bool) {
    for _ in 0..400 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never came: {what}");
}

async fn the_engine_looks_after_its_streamer() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config.yaml");
    let config = Config { state_dir: folder.path().join("state"), listen_host: "127.0.0.1".into(), http_port: 0, tls_port: 0, tailscale_enabled: false, sunshine_port: free_port(), ..Default::default() };
    config.save(&path).unwrap();
    let places = Places { state: config.state_dir.clone(), program: folder.path().join("program"), settings: folder.path().join("settings"), signalling: free_port() };
    let (internet, sources) = Internet::open().await;

    let stage = Screens::with(&["DELL"]);
    stage.0.lock().unwrap().push(Monitor { id: "id-VDD".into(), ours: true, ..Default::default() });
    let engine = Engine::open_with(&path, |_| places.clone(), sources, Desk { screens: Box::new(stage), usb_control: ([127, 0, 0, 1], free_port()).into(), ..Desk::none() }).unwrap();
    let socket: PathBuf = if cfg!(windows) { format!(r"\\.\pipe\usbridge-streamer-test-{}", std::process::id()).into() } else { folder.path().join("admin.sock") };
    let running = tokio::spawn({
        let (engine, socket) = (engine.clone(), socket.clone());
        async move { engine.run(&socket).await }
    });
    engine.bound().wait_for(Option::is_some).await.unwrap();
    let admin = Admin::new(socket);
    assert!(admin.moonlight_pin("1234").await.is_err());

    // With nothing here, it gets the free license, the streamer, and starts it.
    until("the start", async || admin.streamer_running().await.unwrap()).await;
    let state = admin.entitlement().await.unwrap();
    assert_eq!((state.active_backend.as_str(), state.rustshine_version.as_str(), state.webrtc_enabled), ("rustshine", "v1.2.3", true));
    until("the answer", async || net::is_open(config.sunshine_port).await).await;
    let settings = fs::read_to_string(places.config(Kind::Usbridge).unwrap()).unwrap();
    assert!(settings.contains("nvidia_power_mode = max") && settings.contains("mic_sink = usb") && settings.contains("apps.json"));
    assert_eq!(admin.web_login().await.unwrap().0, "usbridge");

    // Two Moonlights, which both say they are the same.
    assert!(admin.moonlight_pin("9").await.is_err());
    for count in 1..=2 {
        admin.moonlight_pin("1234").await.unwrap();
        until("the client", async || admin.moonlight_clients().await.unwrap().len() == count).await;
    }
    until("Sunshine knows them too", async || fs::read_to_string(places.state.join("sunshine/sunshine_state.json")).unwrap().matches("BEGIN").count() == 2).await;
    let clients = admin.moonlight_clients().await.unwrap();
    assert_eq!(clients[0].name, "Phone");
    admin.unpair(&clients[0].uuid).await.unwrap();
    let left = admin.moonlight_clients().await.unwrap();
    assert_eq!((left.len(), &left[0].uuid), (1, &clients[1].uuid));

    // A crash is not the end.
    until("the new start", async || engine.streamer.submit_pin("crash").await.is_err_and(|e| e.to_string().contains("answer"))).await;
    until("the second life", async || engine.streamer.clients().await.first().is_some_and(|c| c.name == "Phone")).await;

    // A changed port and its settings.
    let port = free_port();
    admin.set_streamer_port(port).await.unwrap();
    assert!(net::is_open(port).await);
    assert_eq!(engine.config().sunshine_port, port);
    admin.set_webrtc(false).await.unwrap();
    assert!(!admin.entitlement().await.unwrap().webrtc_enabled);

    // The list of applications.
    let mut apps = admin.apps().await.unwrap();
    apps.push(HostApp { name: "Doom".into(), cmd: "doom".into(), ..Default::default() });
    assert!(!admin.set_apps(&apps).await.unwrap());
    assert_eq!(admin.apps().await.unwrap().last().unwrap().name, "Doom");

    // This streamer cannot keep anybody from the mouse.
    let viewer = engine.create_share("", "Anna", Policy::viewer(), 0, false).unwrap();
    assert!(engine.pair_guest(&viewer.id, &"0".repeat(64), "1234").await.is_err());
    assert!(admin.choose_streamer("sunshine").await.is_err(), "nobody signed it");
    assert!(admin.streamer_running().await.unwrap());

    // A new version, by itself and not.
    assert!(state.linked && state.tier == "free" && !engine.paid());
    internet.version.store(4, Ordering::Relaxed);
    admin.set_streamer_auto_update(false).await.unwrap();
    admin.check_streamer_update("rustshine").await.unwrap();
    until("the update", async || admin.entitlement().await.unwrap().rustshine_version == "v1.2.4").await;
    until("it runs again", async || net::is_open(port).await).await;
    assert_eq!(admin.moonlight_clients().await.unwrap().len(), 1);
    internet.version.store(2, Ordering::Relaxed);
    admin.check_streamer_update("rustshine").await.unwrap();
    until("the look", async || !admin.entitlement().await.unwrap().rustshine_update_in_progress).await;
    assert_eq!(admin.entitlement().await.unwrap().rustshine_version, "v1.2.4", "never back");

    // The benchmark: a picture, and another monitor for every streamer.
    let shown = engine.bench_picture(144).await.unwrap();
    assert_eq!((shown.monitor.as_str(), shown.content.as_str()), ("id-DELL", "a drive at 144 fps"));
    assert!(engine.bench_status().await.video.playing);
    engine.bench_monitor("virtual:1280x720@60", true).await.unwrap();
    let switched = engine.bench_streamer("rustshine").await.unwrap();
    assert_eq!((switched.stopped, engine.bench_status().await.video.playing), (Some(Kind::Usbridge), false));
    assert_eq!(engine.bench_streamer("rustshine").await.unwrap(), Default::default(), "it runs as it should");
    engine.bench_monitor("", false).await.unwrap();
    assert!(net::is_open(port).await && !engine.streamer.pin().starts_with("virtual:"));

    // Browsers from afar: guests may, and with a paid plan the owner.
    assert_eq!(admin.buy("pro").await.unwrap(), "https://pay.example/1");
    assert!(admin.entitlement().await.unwrap().link_in_progress);
    *internet.tier.lock().unwrap() = "pro";
    until("the payment", async || engine.paid()).await;
    let folder = config.state_dir.join("rustshine");
    until("the servers", async || folder.join("turn-credentials.json").is_file()).await;
    assert!(fs::read_to_string(folder.join("entitlement.token")).unwrap().starts_with("usbent1."));
    until("both answers", async || internet.relayed.lock().unwrap().len() >= 2).await;
    let mut relayed = internet.relayed.lock().unwrap().clone();
    relayed.sort_by_key(|a| a["request_id"].to_string());
    assert!(relayed[0]["sdp"].as_str().unwrap().starts_with("answer to"), "{relayed:?}");
    assert_eq!(relayed[1]["message"], "guest_auth_failed");

    // The account.
    assert_eq!(admin.sign_in().await.unwrap(), "https://usbridge.example/login");
    until("the login", async || !admin.account().await.unwrap().licenses.is_empty()).await;
    let account = admin.account().await.unwrap();
    assert!(account.logged_in && account.licenses[0].on_this_device && !account.licenses[1].on_this_device);
    admin.move_license("other").await.unwrap();
    assert!(admin.move_license("mine").await.is_err());
    assert_eq!(admin.account().await.unwrap().last_error, "Moved too often");
    admin.sign_out().await.unwrap();
    assert_eq!(admin.account().await.unwrap(), Default::default());

    // The broker for USB devices comes when the owner agrees, and knows what
    // was chosen before.
    let usb = admin.usb().await.unwrap();
    assert!(!usb.consent_given && !usb.broker_alive && !config.state_dir.join("usb-broker").exists());
    assert!(engine.usb.set_text_mode(TextMode::Clipboard).await.is_err());
    admin.enable_usb().await.unwrap();
    until("the broker", async || admin.usb().await.unwrap().dongle.is_some_and(|d| d.firmware == engine.config().master_key && d.error == "clipboard")).await;

    engine.streamer.submit_pin("stream").await.unwrap();
    until("the session", async || admin.session_active().await.unwrap()).await;
    let old = engine.config().master_key;
    engine.regenerate_key().await.unwrap();
    assert!(engine.config().master_key != old && engine.streamer.clients().await.is_empty());

    // The old key must not open anything.
    until("the broker's new key", async || admin.usb().await.unwrap().dongle.is_some_and(|d| d.firmware == engine.config().master_key)).await;

    engine.stop();
    running.await.unwrap().unwrap();
    assert!(!net::is_open(port).await, "it ends with the engine");
}
