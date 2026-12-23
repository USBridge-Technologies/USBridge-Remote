//! The window with an engine that lives in memory: `cargo run --example demo`.
//! Touches nothing of a real agent. The PIN is 1234; `guest` connects somebody.

#[path = "../tests/sample/mod.rs"]
mod sample;

use std::sync::Arc;

use slint::ComponentHandle;
use usbridge_agent::{app::App, ui::AgentWindow};
use usbridge_agent_admin::{Admin, fake::Fake};
use usbridge_agent_host::autostart::Pretend;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    let _inside = runtime.enter();
    let engine = Fake::start("demo");
    sample::fill(&engine);
    sample::waiting(&engine);
    if std::env::args().any(|a| a == "guest") {
        sample::guest(&engine);
    }
    let window = AgentWindow::new()?;
    App::new(Admin::new(engine.path().to_owned()), Arc::new(Pretend::default()), runtime.handle().clone(), &window).start();
    window.run()?;
    Ok(())
}
