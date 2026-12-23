//! The window of a computer without the service brings an engine of its own.

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use i_slint_backend_testing::init_no_event_loop;
use usbridge_agent::{app::App, local, ui::AgentWindow};
use usbridge_agent_admin::Admin;
use usbridge_agent_engine::{Desk, Engine, cloud::Sources, streamer::kind::Places};
use usbridge_agent_host::autostart::Pretend;

#[test]
fn there_is_always_one_engine() {
    init_no_event_loop();
    let folder = tempfile::tempdir().unwrap();
    let settings = folder.path().join("config.yaml");
    fs::write(&settings, "listen_host: 127.0.0.1\nhttp_port: 0\ntls_port: 0\ntls_enabled: false\ntailscale_enabled: false\nstate_dir: state\n").unwrap();
    let socket: PathBuf = if cfg!(windows) { format!(r"\\.\pipe\usbridge-agent-test-local-{}", std::process::id()).into() } else { folder.path().join("admin.sock") };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let admin = Admin::new(socket.clone());
    let app = App::new(admin.clone(), Arc::new(Pretend::default()), runtime.handle().clone(), &AgentWindow::new().unwrap());
    let (quit, quitting) = tokio::sync::watch::channel(false);
    runtime.block_on(async {
        let window = tokio::spawn(local::look_after(app, socket, quitting, || false, move || Engine::open_with(&settings, Places::new, Sources::none(), Desk::none())));
        let answers = async |wanted: bool| {
            for _ in 0..200 {
                if admin.config().await.is_ok() == wanted {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            false
        };
        assert!(answers(true).await, "no engine");
        admin.make_room().await.unwrap();
        assert!(answers(false).await, "it does not make room");
        quit.send(true).unwrap();
        assert_eq!(tokio::time::timeout(Duration::from_secs(20), window).await.unwrap().unwrap(), None);
    });
}
