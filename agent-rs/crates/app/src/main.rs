#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use slint::ComponentHandle;
use usbridge_agent::{app::App, ui::AgentWindow};
use usbridge_agent_admin::{Admin, transport};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_max_level(tracing::Level::INFO).init();
    let mut arguments = std::env::args().skip(1);
    let mut path = transport::default_path();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--attach" => path = arguments.next().ok_or("--attach needs the engine's address")?.into(),
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    let runtime = tokio::runtime::Runtime::new()?;
    let window = AgentWindow::new()?;
    let app = App::new(Admin::new(path), runtime.handle().clone(), &window);
    app.start();
    window.run()?;
    Ok(())
}
