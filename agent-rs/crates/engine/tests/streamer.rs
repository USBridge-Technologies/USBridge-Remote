//! Runs the engine with a program that behaves like the USBridge Streamer:
//! this test itself, started under that name.

use std::{env, fs, net::TcpListener, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}, time::Duration};

use axum::{Json, Router, extract::State, http::{HeaderMap, StatusCode}, routing::{get, post}};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use serde_json::{Value, json};
use tokio_rustls::TlsAcceptor;
use usbridge_agent_admin::{Admin, types::{HostApp, Policy}};
use usbridge_agent_engine::{Engine, config::Config, net, streamer::kind::{Kind, Places}};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let after = |name: &str| args.iter().skip_while(|a| *a != name).nth(1).cloned();
    if let Some(at) = args.iter().position(|a| a == "--creds") {
        fs::write(after("--credentials-path").unwrap(), format!("{}:{}", args[at + 1], args[at + 2])).unwrap();
        return;
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    match after("--http-port") {
        Some(port) => runtime.block_on(play(port.parse::<u16>().unwrap() + 1, after("--credentials-path").unwrap(), after("--state-dir").unwrap())),
        None if args.iter().any(|a| a == "--list") => {}
        None => {
            runtime.block_on(the_engine_looks_after_its_streamer());
            println!("test the_engine_looks_after_its_streamer ... ok");
        }
    }
}

struct Stage {
    login: String,
    paired: PathBuf,
    streaming: AtomicBool,
}

async fn play(port: u16, credentials: String, state: String) {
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

impl Stage {
    fn answer(&self, headers: &HeaderMap, answer: Value) -> Result<Json<Value>, (StatusCode, String)> {
        if headers.get("authorization").is_some_and(|a| a.as_bytes() == self.login.as_bytes()) { Ok(Json(answer)) } else { Err((StatusCode::UNAUTHORIZED, String::new())) }
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

async fn until(what: &str, check: impl AsyncFn() -> bool) {
    for _ in 0..200 {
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
    let config = Config { state_dir: folder.path().join("state"), listen_host: "127.0.0.1".into(), http_port: 0, sunshine_port: free_port(), ..Default::default() };
    config.save(&path).unwrap();
    let places = Places { state: config.state_dir.clone(), program: folder.path().join("program"), settings: folder.path().join("settings"), signalling: free_port() };
    let program = places.downloaded_program(Kind::Usbridge);

    let engine = Engine::open_with(&path, |_| places.clone()).unwrap();
    let socket: PathBuf = if cfg!(windows) { format!(r"\\.\pipe\usbridge-streamer-test-{}", std::process::id()).into() } else { folder.path().join("admin.sock") };
    let running = tokio::spawn({
        let (engine, socket) = (engine.clone(), socket.clone());
        async move { engine.run(&socket).await }
    });
    engine.bound().wait_for(Option::is_some).await.unwrap();
    let admin = Admin::new(socket);
    assert!(!admin.streamer_running().await.unwrap());
    assert!(admin.moonlight_pin("1234").await.is_err());

    // It starts by itself as soon as it is there.
    fs::create_dir_all(program.parent().unwrap()).unwrap();
    fs::copy(env::current_exe().unwrap(), &program).unwrap();
    fs::write(program.with_file_name("VERSION"), "v1.2.3\n").unwrap();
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
    assert!(admin.choose_streamer("sunshine").await.is_err(), "it is not here");
    assert!(admin.streamer_running().await.unwrap());

    engine.streamer.submit_pin("stream").await.unwrap();
    until("the session", async || admin.session_active().await.unwrap()).await;
    let old = engine.config().master_key;
    engine.regenerate_key().await.unwrap();
    assert!(engine.config().master_key != old && engine.streamer.clients().await.is_empty());

    engine.stop();
    running.await.unwrap().unwrap();
    assert!(!net::is_open(port).await, "it ends with the engine");
}
