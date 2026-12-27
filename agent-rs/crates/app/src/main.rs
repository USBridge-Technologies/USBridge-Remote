#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{env, future::pending, path::{Path, PathBuf}, process::{Command, ExitCode}, sync::Arc, time::{Duration, Instant}};

use slint::{ComponentHandle, winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent}};
use tokio::{runtime::Runtime, sync::watch, time::sleep};
use usbridge_agent::{app::App, kept, local, logs, scale, shortcuts, single::{self, Single}, tray, ui::{AgentTray, AgentWindow}, words};
use usbridge_agent_admin::{Admin, transport};
use usbridge_agent_engine::{Engine, config, engine::EngineError, permits, renew, virtual_monitor};
use usbridge_agent_host::{about, autostart, service};

type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

/// Whoever had the lock may be about to end.
const PATIENCE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        tracing::error!(target: "agent", %error, "it ends");
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

struct Options {
    /// The engine's address.
    socket: PathBuf,
    settings: PathBuf,
    /// Only the engine, for a computer without a screen or a service.
    headless: bool,
    /// Started by our own service, which tells it when to end.
    in_session: bool,
    /// Only the icon at first.
    tray: bool,
}

/// Another one than that of the agent of this computer.
fn socket_apart(folder: &Path) -> PathBuf {
    if cfg!(windows) {
        let name: String = folder.to_string_lossy().chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        return format!(r"\\.\pipe\usbridge-agent-{name}").into();
    }
    folder.join("admin.sock")
}

/// The driver of the virtual monitor is there only once.
fn settle() {
    if config::apart().is_none() {
        permits::settle();
    }
}

/// None if there was only something to do.
fn options() -> Result<Option<Options>> {
    let mut options = Options { socket: transport::default_path(), settings: config::default_path(), headless: false, in_session: false, tray: false };
    let mut arguments = env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or(format!("{argument} needs a value"));
        match argument.as_str() {
            "--attach" => options.socket = value()?.into(),
            "--config" => options.settings = value()?.into(),
            "--apart" => {
                let folder = std::path::absolute(value()?)?;
                options.settings = folder.join("config.yaml");
                options.socket = socket_apart(&folder);
                config::stay_apart(folder);
            }
            "--headless" => options.headless = true,
            service::ENGINE => options.in_session = true,
            "--tray" => options.tray = true,
            // A new version is put in place by the old one with more rights.
            "--put-update" => return if renew::put_from(value()?.as_ref()) { Ok(None) } else { Err("the update is not installed".into()) },
            virtual_monitor::GUARD => return Ok(virtual_monitor::bring_back_after(value()?.as_ref()).map(|()| None)?),
            #[cfg(windows)]
            "--install-service" => return Ok(service::install().map(|()| None)?),
            #[cfg(windows)]
            "--uninstall-service" => return Ok(service::remove().map(|()| None)?),
            other => return Err(format!("unknown argument {other:?}").into()),
        }
    }
    Ok(Some(options))
}

fn run() -> Result<ExitCode> {
    // The agent draws the picture of the benchmark itself.
    if env::args().nth(1).is_some_and(|a| a == usbridge_bench::NAME) {
        usbridge_bench::run(usbridge_bench::Options::parse(env::args().skip(2))?)?;
        return Ok(ExitCode::SUCCESS);
    }
    let Some(options) = options()? else { return Ok(ExitCode::SUCCESS) };
    let folder = options.settings.parent().unwrap_or(Path::new(".")).to_owned();
    if !options.headless {
        logs::start(&folder, "window");
        return with_window(options, &folder);
    }
    #[cfg(windows)]
    if !options.in_session {
        logs::start(&folder, "service");
        if service::run()? {
            return Ok(ExitCode::SUCCESS);
        }
        return headless(&options);
    }
    logs::start(&folder, "engine");
    headless(&options)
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
    command.args(env::args_os().skip(1)).spawn().map(drop)
}

/// Until whoever started it wants it to end.
async fn told_to_end(in_session: bool) {
    #[cfg(windows)]
    if in_session {
        let (tell, told) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tell.send(service::wait_for_stop());
        });
        return match told.await {
            Ok(Ok(())) => {}
            // It is ended the hard way, then.
            _ => pending().await,
        };
    }
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let _ = in_session;
        if let Ok(mut end) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = end.recv() => return,
                _ = tokio::signal::ctrl_c() => return,
            }
        }
    }
    if tokio::signal::ctrl_c().await.is_err() {
        pending::<()>().await;
    }
}

async fn open_soon(settings: &Path) -> Result<Arc<Engine>, EngineError> {
    let start = Instant::now();
    loop {
        match Engine::open(settings) {
            Err(EngineError::Busy) if start.elapsed() < PATIENCE => sleep(Duration::from_secs(1)).await,
            done => return done,
        }
    }
}

/// Whether the system starts the program again if it fails.
fn is_looked_after(options: &Options) -> bool {
    options.in_session || env::var("SYSTEMD_EXEC_PID").is_ok_and(|id| id == std::process::id().to_string())
}

fn headless(options: &Options) -> Result<ExitCode> {
    let runtime = Runtime::new()?;
    // Opened inside the runtime: the engine starts work of its own.
    let successor = runtime.block_on(async {
        let engine = open_soon(&options.settings).await?;
        settle();
        local::work(engine.clone(), &options.socket, told_to_end(options.in_session)).await?;
        Ok::<_, EngineError>(engine.successor())
    })?;
    // The runtime ends what still works, and with it the lock.
    runtime.shutdown_timeout(Duration::from_secs(5));
    match successor {
        Some(_) if is_looked_after(options) => Ok(service::RENEWED.into()),
        Some(program) => follow(&program).map(|()| ExitCode::SUCCESS).map_err(Into::into),
        None => Ok(ExitCode::SUCCESS),
    }
}

/// Whether made up input could reach the window now. On Wayland only the
/// window knows where the pointer is.
#[cfg(target_os = "linux")]
fn tell_the_lock(event: &WindowEvent) {
    use usbridge_agent_host::window_lock::{focused, under_pointer};
    match event {
        WindowEvent::CursorEntered { .. } | WindowEvent::CursorMoved { .. } => under_pointer(true),
        WindowEvent::CursorLeft { .. } => under_pointer(false),
        WindowEvent::Focused(is) => focused(*is),
        // A hidden window may not hear that the pointer is gone.
        WindowEvent::CloseRequested | WindowEvent::Destroyed => {
            under_pointer(false);
            focused(false);
        }
        _ => {}
    }
}

fn with_window(options: Options, folder: &Path) -> Result<ExitCode> {
    // The icon alone must not wait for, or disturb, a window that is there.
    let patience = if options.tray { Duration::ZERO } else { Duration::from_millis(500) };
    let Some(single) = Single::take(folder, patience) else {
        if !options.tray {
            single::call(folder);
        }
        return Ok(ExitCode::SUCCESS);
    };
    let runtime = Runtime::new()?;
    let window = AgentWindow::new()?;
    kept::start(folder.join("window.json"));
    words::start();
    scale::start();
    window.window().on_winit_window_event(|window, event: &WindowEvent| {
        #[cfg(target_os = "linux")]
        tell_the_lock(event);
        if scale::hear(window, event) || shortcuts::hear(window, event) { EventResult::PreventDefault } else { EventResult::Propagate }
    });
    let autostart: Arc<dyn autostart::Autostart> = if config::apart().is_some() { Arc::new(autostart::Never) } else { Arc::new(autostart::System) };
    let app = App::new(Admin::new(options.socket.clone()), autostart, runtime.handle().clone(), &window);
    let icon = if about::has_tray() { Some(AgentTray::new()?) } else { None };
    if let Some(icon) = &icon {
        tray::bind(&app, &window, icon);
        icon.show()?;
    }
    app.start();
    let single = Arc::new(single);
    runtime.spawn(single.clone().listen(app.clone()));
    let (quit, quitting) = watch::channel(false);
    let settings = options.settings.clone();
    let engine = runtime.spawn(async move {
        let successor = local::look_after(app, options.socket, quitting, || config::apart().is_none() && service::is_active(), || Engine::open(&settings).inspect(|_| settle())).await;
        if successor.is_some() {
            let _ = slint::quit_event_loop();
        }
        successor
    });
    // Without an icon a window nobody sees could never be opened again.
    if !options.tray || icon.is_none() {
        window.show()?;
    }
    slint::run_event_loop()?;
    let _ = window.hide();
    drop(icon);
    let _ = quit.send(true);
    let successor = runtime.block_on(engine)?;
    runtime.shutdown_timeout(Duration::from_secs(5));
    drop(single);
    if let Some(program) = successor {
        follow(&program)?;
    }
    Ok(ExitCode::SUCCESS)
}
