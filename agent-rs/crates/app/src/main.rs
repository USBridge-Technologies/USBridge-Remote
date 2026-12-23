#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

use slint::ComponentHandle;
use usbridge_agent::{app::App, ui::AgentWindow};
use usbridge_agent_admin::{Admin, transport};
use usbridge_agent_engine::{Engine, config, permits};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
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
            "--config" => settings = arguments.next().ok_or("--config needs a file")?.into(),
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    let runtime = tokio::runtime::Runtime::new()?;
    if headless {
        // Opened inside the runtime: the engine starts work of its own.
        return runtime.block_on(async {
            let engine = Engine::open(&settings)?;
            permits::settle();
            tokio::select! {
                result = engine.run(&path) => result?,
                _ = tokio::signal::ctrl_c() => {}
            }
            Ok(())
        });
    }
    let window = AgentWindow::new()?;
    let app = App::new(Admin::new(path), runtime.handle().clone(), &window);
    app.start();
    window.run()?;
    Ok(())
}
