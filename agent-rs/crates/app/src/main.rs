#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{path::Path, process::{Command, ExitCode}, time::Duration};

use slint::ComponentHandle;
use usbridge_agent::{app::App, ui::AgentWindow};
use usbridge_agent_admin::{Admin, transport};
use usbridge_agent_engine::{Engine, config, permits, renew};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Starts the new version the way this one was started.
fn follow(program: &Path) -> std::io::Result<()> {
    let mut command = if program.extension().is_some_and(|e| e == "app") {
        let mut open = Command::new("open");
        open.arg("-n").arg(program).arg("--args");
        open
    } else {
        Command::new(program)
    };
    command.args(std::env::args_os().skip(1)).spawn().map(drop)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).init();
    let mut arguments = std::env::args().skip(1);
    let mut path = transport::default_path();
    let mut settings = config::default_path();
    let mut headless = false;
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--attach" => path = arguments.next().ok_or("--attach needs the engine's address")?.into(),
            // Only the engine, for a computer without a screen or a service.
            "--headless" => headless = true,
            // A new version is put in place by the old one with more rights.
            "--put-update" => {
                let folder = arguments.next().ok_or("--put-update needs a folder")?;
                return if renew::put_from(folder.as_ref()) { Ok(()) } else { Err("the update is not installed".into()) };
            }
            "--config" => settings = arguments.next().ok_or("--config needs a file")?.into(),
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    let runtime = tokio::runtime::Runtime::new()?;
    if headless {
        // Opened inside the runtime: the engine starts work of its own.
        let successor = runtime.block_on(async {
            let engine = Engine::open(&settings)?;
            permits::settle();
            tokio::select! {
                result = engine.clone().run(&path) => result?,
                _ = tokio::signal::ctrl_c() => {}
            }
            Ok::<_, Box<dyn std::error::Error>>(engine.successor())
        })?;
        // The runtime ends what still works, and with it the lock.
        runtime.shutdown_timeout(Duration::from_secs(5));
        if let Some(program) = successor {
            follow(&program)?;
        }
        return Ok(());
    }
    let window = AgentWindow::new()?;
    let app = App::new(Admin::new(path), runtime.handle().clone(), &window);
    app.start();
    window.run()?;
    Ok(())
}
