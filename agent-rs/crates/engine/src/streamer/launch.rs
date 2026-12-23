//! Sets a streamer up and tells how to start it.

use std::{fs, path::{Path, PathBuf}, time::Duration};

use rand::RngCore;
use usbridge_agent_host::{kwin, launcher, screens::made::Named};

use super::{StreamerError, apps, conf, kind::{Family, Kind, Places}, outputs::{self, VIRTUAL}, process::{Plan, command}, trust::{self, Trust}, web::Web};
use crate::{Engine, config::Config, files, hwid, net, permits, usb};

/// Where a streamer finds the part that makes USB devices.
const USB_CONTROL: &str = "USBRIDGE_USB_BROKER_CONTROL";

fn secret(bytes: usize) -> String {
    let mut secret = vec![0; bytes];
    rand::thread_rng().fill_bytes(&mut secret);
    hex::encode(secret)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Writes the settings a streamer has to have, and gives it a password that
/// only the agent knows.
pub async fn prepare(kind: Kind, places: &Places, trust: &Trust, config: &Config, http: &reqwest::Client, made: Option<Named>) -> Result<(Plan, Web), StreamerError> {
    let program = places.program(kind).ok_or(StreamerError::NotInstalled(kind.title()))?;
    let program = take_update(kind, program);
    apps::adopt(places);
    let family = kind.family();
    let data = places.data(family);
    fs::create_dir_all(&data)?;
    if family == Family::Sunshine {
        trust::put_damaged_aside(places);
    }
    trust.reconcile()?;
    if let Some(path) = places.config(kind) {
        let own = settings(kind, places, config);
        conf::set(&path, &own.iter().map(|(k, v)| (*k, v.as_str())).collect::<Vec<_>>())?;
        let missing: Vec<_> = at_first(kind).iter().copied().filter(|(key, _)| conf::get(&path, key).is_empty()).collect();
        conf::set(&path, &missing)?;
        if cfg!(target_os = "linux") && kind == Kind::Usbridge && conf::get(&path, "adapter_name").is_empty() {
            conf::set(&path, &[("adapter_name", &card())])?;
        }
        if cfg!(target_os = "linux") && kind == Kind::Sunshine {
            let needed = is_all_nvidia(&connected(), |card| fs::read_to_string(format!("/sys/class/drm/{card}/device/vendor")).unwrap_or_default());
            // What the owner chose stays.
            match conf::get(&path, "encoder").as_str() {
                NVENC if !needed => conf::set(&path, &[("encoder", "")])?,
                other if needed && other != NVENC => conf::set(&path, &[("encoder", NVENC)])?,
                _ => false,
            };
        }
    }
    outputs::translate(places, kind)?;
    outputs::tell_of_virtual(places, kind, made)?;

    let mut plan = Plan {
        folder: folder(&program),
        log: places.log(),
        note: places.state.join("streamer.pid"),
        env: vec![(USB_CONTROL, usb::control().to_string())],
        ..Default::default()
    };
    if cfg!(windows) {
        // Without it Windows tells some streamers a smaller screen than there is.
        plan.env.push(("__COMPAT_LAYER", "HIGHDPIAWARE".into()));
    }
    let password = match family {
        Family::Usbridge => {
            let file = places.config(kind).expect("it has settings").with_file_name("rustshine_server_credentials");
            let login = vec!["--credentials-path".into(), text(&file)];
            plan.args = usbridge(places, config, &file);
            plan.env.push(("USBRIDGE_WEBTRANSPORT", if config.rustshine_webtransport_disabled { "0" } else { "1" }.into()));
            set_password(kind, places, &program, login).await?
        }
        Family::Sunshine => {
            plan.args = sunshine(kind, places);
            set_password(kind, places, &program, plan.args.clone()).await?
        }
        Family::Punktfunk => {
            apps::write_for_punktfunk(places)?;
            let token = secret(32);
            plan.args = vec!["serve".into(), "--gamestream".into(), "--mgmt-bind".into(), format!("127.0.0.1:{}", config.sunshine_port)];
            plan.env.extend([("PUNKTFUNK_MGMT_TOKEN", token.clone()), ("PUNKTFUNK_CONFIG_DIR", text(&data)), ("PUNKTFUNK_PERF", "1".into())]);
            let pin = outputs::pin(places, kind);
            if !pin.is_empty() && !pin.starts_with(VIRTUAL) {
                plan.env.push(("PUNKTFUNK_CAPTURE_MONITOR", pin));
            }
            token
        }
    };
    plan.program = program;
    Ok((plan, Web { kind, port: config.sunshine_port, password, http: http.clone() }))
}

/// It can pass on whatever a USB device says, not only what Moonlight knows.
pub async fn has_usb_bridge(kind: Kind, plan: &Plan) -> bool {
    let question = if kind == Kind::Punktfunk { "usbridge-bridge" } else { "--usbridge-bridge" };
    let answer = tokio::time::timeout(Duration::from_secs(5), command(&plan.program).arg(question).current_dir(&plan.folder).output()).await;
    answer.is_ok_and(|a| a.is_ok_and(|a| a.status.success() && String::from_utf8_lossy(&a.stdout).contains("usbridge-bridge 1")))
}

/// An update that could not replace the program while it ran lies beside it.
fn take_update(kind: Kind, program: PathBuf) -> PathBuf {
    let new = program.with_added_extension("new");
    if kind == Kind::Usbridge && new.is_file() {
        let old = program.with_added_extension("old");
        let _ = fs::remove_file(&old);
        if fs::rename(&program, &old).is_ok() && fs::rename(&new, &program).is_err() {
            let _ = fs::rename(&old, &program);
        }
    }
    program
}

/// Sunshine for Linux looks for its pictures from the top of its folder.
fn folder(program: &Path) -> PathBuf {
    let own = program.parent().unwrap_or(Path::new(""));
    match program.ancestors().nth(3) {
        Some(top) if own.ends_with("usr/bin") => top.to_owned(),
        _ => own.to_owned(),
    }
}

/// Settings that are the agent's to decide.
fn settings(kind: Kind, places: &Places, config: &Config) -> Vec<(&'static str, String)> {
    let two_pass = if config.two_pass() { "quarter_res" } else { "disabled" };
    let fast = if config.power_mode() == "max" { "enabled" } else { "disabled" };
    let mut settings = vec![("nvenc_twopass", two_pass.to_owned()), ("nvenc_latency_over_power", fast.to_owned())];
    if cfg!(target_os = "linux") && let Some(mode) = capture_mode(kind, config) {
        settings.push(("capture", mode));
    }
    if kind == Kind::Usbridge {
        settings.extend([("nvidia_power_mode", config.power_mode().to_owned()), ("file_apps", text(&places.apps()))]);
        return settings;
    }
    // Its page is for the agent alone.
    settings.extend([("web_bind_address", "127.0.0.1".into()), ("port", (config.sunshine_port - 1).to_string())]);
    if matches!(kind, Kind::Vibepollo | Kind::Rubylight) {
        // Displays are the agent's work.
        settings.extend([("virtual_display_mode", "disabled".into()), ("dd_configuration_option", "disabled".into())]);
    }
    if kind == Kind::Rubylight {
        let data = places.data(Family::Sunshine);
        let state = text(&data.join("sunshine_state.json"));
        settings.extend([
            ("gamepad", "none".into()),
            ("file_state", state.clone()),
            ("credentials_file", state),
            ("file_apps", text(&places.apps())),
            ("cert", text(&data.join("cert.pem"))),
            ("pkey", text(&data.join("pkey.pem"))),
        ]);
    }
    settings
}

/// How it captures the screen (Linux), unless that is its own business.
fn capture_mode(kind: Kind, config: &Config) -> Option<String> {
    let chosen = config.capture_modes.get(kind.id()).filter(|m| !m.is_empty()).cloned();
    match kind {
        // Without a graphics card it falls back to X11 by itself.
        Kind::Usbridge => Some("kms".into()),
        Kind::Sunshine | Kind::Vibepollo => Some(chosen.unwrap_or_else(|| permits::best_capture().into())),
        Kind::Rubylight | Kind::Punktfunk => None,
    }
}

pub fn captures_directly(kind: Kind, config: &Config) -> bool {
    capture_mode(kind, config).is_some_and(|mode| mode == "kms")
}

/// Through the program that gives it the right to read the graphics card, if
/// that is installed.
pub fn with_rights(kind: Kind, places: &Places, config: &Config, plan: &mut Plan) {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    if kind == Kind::Punktfunk && permits::is_kde() && let Err(error) = kwin::introduce(&plan.program) {
        tracing::warn!(target: "streamer", %error, "KWin may not show it the screen");
    }
    if !captures_directly(kind, config) {
        return;
    }
    Engine::refresh_launcher(kind, places);
    let start = permits::launched(kind, places).and_then(|streamer| launcher::start(&streamer));
    match start {
        Some((program, mut args)) => {
            args.append(&mut plan.args);
            (plan.program, plan.args) = (program, args);
        }
        // KWin's own way needs no rights, and other desktops would ask.
        None if kind == Kind::Vibepollo && !config.capture_modes.contains_key(kind.id()) && permits::is_kde_on_wayland() => {
            if let Some(Err(error)) = places.config(kind).map(|path| conf::set(&path, &[("capture", "kwin")])) {
                tracing::warn!(target: "streamer", %error, "its settings cannot be written");
            }
        }
        None => {}
    }
}

/// Where monitors are plugged in: `card1-HDMI-A-1`.
fn connected() -> Vec<String> {
    let plugs = fs::read_dir("/sys/class/drm").into_iter().flatten().flatten();
    let connected = plugs.filter(|p| fs::read_to_string(p.path().join("status")).is_ok_and(|s| s.trim() == "connected"));
    connected.filter_map(|p| p.file_name().into_string().ok()).collect()
}

/// The first graphics card with a monitor. A path is needed even without one,
/// or the streamer looks for a capture card.
fn card() -> String {
    let connected = connected();
    format!("/dev/dri/{}", connected.iter().filter_map(|plug| Some(plug.split_once('-')?.0)).min().unwrap_or("card0"))
}

const NVENC: &str = "nvenc";

/// Then Sunshine has to be told so: left to find out itself, it miscounts the
/// monitors if there was a virtual one, and takes an encoder that crashes.
fn is_all_nvidia(connected: &[String], vendor: impl Fn(&str) -> String) -> bool {
    let mut real = connected.iter().filter_map(|plug| plug.split_once('-')).filter(|(_, name)| !name.starts_with("Virtual-")).map(|(card, _)| card).peekable();
    real.peek().is_some() && real.all(|card| vendor(card).trim() == "0x10de")
}

/// What a streamer starts with, if nobody chose anything else.
fn at_first(kind: Kind) -> &'static [(&'static str, &'static str)] {
    match kind {
        Kind::Usbridge => &[("midi_sink", "usb"), ("mic_sink", "usb"), ("camera_sink", "usb")],
        Kind::Vibepollo if cfg!(windows) => &[("capture", "ddx")],
        _ => &[],
    }
}

fn usbridge(places: &Places, config: &Config, credentials: &Path) -> Vec<String> {
    let data = places.data(Family::Usbridge);
    let mut args = vec![text(&places.config(Kind::Usbridge).expect("it has settings")), "--http-port".into(), (config.sunshine_port - 1).to_string()];
    let mut add = |name: &str, value: String| args.extend([name.to_owned(), value]);
    add("--hostname", net::host_name());
    add("--credentials-path", text(credentials));
    add("--state-dir", text(&data));
    add("--entitlement-file", text(&data.join("entitlement.token")));
    add("--turn-credentials-file", text(&data.join("turn-credentials.json")));
    add("--hardware-id", hwid::get().to_owned());
    add("--webrtc-port", places.signalling.to_string());
    add("--webrtc-shared-secret", config.master_key.clone());
    add("--fec-percentage", "30".into());
    if config.rustshine_webrtc_disabled {
        args.push("--webrtc-disable".into());
    }
    args
}

fn sunshine(kind: Kind, places: &Places) -> Vec<String> {
    let data = places.data(Family::Sunshine);
    if kind == Kind::Rubylight {
        return vec!["--config-dir".into(), text(&data), "--no-tray".into()];
    }
    let state = text(&data.join("sunshine_state.json"));
    vec![
        text(&data.join("sunshine.conf")),
        format!("file_state={state}"),
        format!("credentials_file={state}"),
        format!("file_apps={}", text(&places.apps())),
        format!("log_path={}", text(&data.join("sunshine.log"))),
        format!("pkey={}", text(&data.join("pkey.pem"))),
        format!("cert={}", text(&data.join("cert.pem"))),
    ]
}

/// The streamer hashes and keeps it itself. The owner can log in with it too,
/// so it is also kept beside.
async fn set_password(kind: Kind, places: &Places, program: &Path, mut args: Vec<String>) -> Result<String, StreamerError> {
    let password = secret(10);
    args.extend(["--creds".into(), kind.login().into(), password.clone()]);
    let done = command(program).args(args).current_dir(folder(program)).output().await?;
    if !done.status.success() {
        let why = String::from_utf8_lossy(&done.stderr);
        return Err(StreamerError::NoPassword(why.lines().next_back().unwrap_or_default().trim().to_owned()));
    }
    if let Some(config) = places.config(kind) {
        files::replace(&config.with_file_name("usbridge_admin_pass"), password.as_bytes())?;
    }
    Ok(password)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Places {
        Places { state: "/s".into(), program: "/p".into(), settings: "/c".into(), signalling: 0 }
    }

    #[test]
    fn a_streamer_is_told_where_its_things_are() {
        let config = Config { master_key: "k".into(), rustshine_webrtc_disabled: true, ..Default::default() };
        let args = usbridge(&places(), &config, Path::new("/c/creds"));
        let after = |name: &str| args.iter().skip_while(|a| *a != name).nth(1).cloned();
        assert_eq!((after("--http-port").as_deref(), after("--webrtc-shared-secret").as_deref()), (Some("47989"), Some("k")));
        assert_eq!(args.last().map(String::as_str), Some("--webrtc-disable"));
        assert!(sunshine(Kind::Sunshine, &places())[1].starts_with("file_state="));
        assert_eq!(sunshine(Kind::Rubylight, &places()).len(), 3);
        let own = settings(Kind::Rubylight, &places(), &config);
        assert!(own.iter().any(|(k, v)| *k == "gamepad" && v == "none") && own.iter().any(|(k, _)| *k == "web_bind_address"));
    }

    #[test]
    fn knows_when_there_is_only_nvidia() {
        let vendor = |card: &str| match card { "card1" => "0x10de\n", "card2" => "0x8086\n", _ => "" }.to_owned();
        let is = |plugs: &[&str]| is_all_nvidia(&plugs.iter().map(|&p| p.to_owned()).collect::<Vec<_>>(), vendor);
        assert!(is(&["card1-HDMI-A-1"]) && is(&["card0-Virtual-1", "card1-HDMI-A-1"]));
        assert!(!is(&["card1-HDMI-A-1", "card2-eDP-1"]) && !is(&["card2-eDP-1"]) && !is(&["card0-Virtual-1"]) && !is(&[]));
    }

    #[test]
    fn works_in_the_folder_the_pictures_are_in() {
        assert_eq!(folder(Path::new("/s/sunshine-host/usr/bin/sunshine")), Path::new("/s/sunshine-host"));
        assert_eq!(folder(Path::new("/s/sunshine-host/sunshine.exe")), Path::new("/s/sunshine-host"));
    }

    #[test]
    fn takes_an_update_that_waits() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("usbridge-streamer.exe");
        fs::write(&program, "1").unwrap();
        fs::write(folder.path().join("usbridge-streamer.exe.new"), "2").unwrap();
        assert_eq!(fs::read_to_string(take_update(Kind::Usbridge, program)).unwrap(), "2");
    }
}
