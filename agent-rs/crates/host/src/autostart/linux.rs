//! Linux: a service of the system, not of the user, because it has to be
//! there before anybody logs in. It works as the user all the same.

use std::{env, fs, io, path::{Path, PathBuf}, process::Command};

use super::{State, program};
use crate::polkit::{as_root, user};

const UNIT: &str = "usbridge-agent.service";
const UNIT_FILE: &str = "/etc/systemd/system/usbridge-agent.service";
/// The icon beside the clock, for the time somebody is logged in.
const WINDOW: &str = "usbridge-agent-tray.desktop";
const MARK: &str = "# --- USBridge greeter-capture hook ---";

/// `$1` is the user, `$2` the file for the unit, `$3` what the login screen
/// has to do and `$4` how to find it; the unit comes in. The groups let the
/// agent use the graphics card and press keys while somebody else, or nobody,
/// is at the computer.
const INSTALL: &str = r#"set -e
new=
getent group usbridge-input >/dev/null || groupadd usbridge-input
for group in render usbridge-input; do
  if getent group $group >/dev/null && ! id -nG "$1" | grep -qw $group; then usermod -aG $group "$1"; new=1; fi
done
cat >"$2"
chmod 0644 "$2"
login=/usr/share/sddm/scripts/Xsetup
if [ -f $login ] && ! grep -qF -e "$4" $login; then printf '%s' "$3" >>$login || true; fi
systemctl daemon-reload
systemctl enable --now usbridge-agent.service
loginctl enable-linger "$1"
if [ -n "$new" ]; then systemctl restart usbridge-agent.service; fi"#;

const REMOVE: &str = r#"systemctl disable --now usbridge-agent.service >/dev/null 2>&1
rm -f "$1" && systemctl daemon-reload"#;

/// The way systemd quotes.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\"").replace('$', "$$").replace('%', "%%"))
}

/// The login screen lets the agent look at it. Some graphics drivers show
/// the screen of another user in no other way.
fn login_screen(user: &str) -> String {
    format!(r#"
{MARK}
mkdir -p /run/usbridge-agent
cp "$XAUTHORITY" /run/usbridge-agent/greeter-xauth 2>/dev/null
echo "$DISPLAY" > /run/usbridge-agent/greeter-display
chown '{user}:' /run/usbridge-agent/greeter-xauth /run/usbridge-agent/greeter-display 2>/dev/null
chmod 0600 /run/usbridge-agent/greeter-xauth /run/usbridge-agent/greeter-display 2>/dev/null
# --- end USBridge greeter-capture hook ---
"#)
}

/// Not after `network-online.target`, which may take a minute: the agent
/// waits for the network by itself.
fn unit(user: &str, home: &str, id: u32, wayland: &str, program: &Path) -> String {
    format!(r#"[Unit]
Description=USBridge Agent
After=network.target dev-uinput.device
Wants=dev-uinput.device
StartLimitIntervalSec=0

[Service]
Type=simple
User={user}
Environment={}
Environment=APPIMAGE_EXTRACT_AND_RUN=1
Environment=XDG_RUNTIME_DIR=/run/user/{id}
Environment=DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{id}/bus
Environment=WAYLAND_DISPLAY={wayland}
ExecStart={} --headless
Restart=on-failure
RestartSec=2

[Install]
WantedBy=multi-user.target
"#, quoted(&format!("HOME={home}")), quoted(&program.to_string_lossy()))
}

/// The one of the desktop that is there now, or its usual name.
fn wayland(id: u32) -> String {
    env::var("WAYLAND_DISPLAY").ok().filter(|name| !name.is_empty()).or_else(|| {
        let names = fs::read_dir(format!("/run/user/{id}")).ok()?.flatten().filter_map(|f| f.file_name().into_string().ok());
        names.filter(|name| name.starts_with("wayland-") && !name.ends_with(".lock")).min()
    }).unwrap_or_else(|| "wayland-0".into())
}

fn window_file() -> PathBuf {
    let home = || PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config");
    env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()).map_or_else(home, PathBuf::from).join("autostart").join(WINDOW)
}

fn window(program: &Path) -> String {
    let program = program.to_string_lossy().replace('\\', r"\\\\").replace('"', "\\\\\"").replace('`', r"\\`").replace('$', r"\\$").replace('%', "%%");
    format!("[Desktop Entry]\nType=Application\nName=USBridge Agent (tray)\nComment=Shows how the USBridge Agent is doing\nExec=\"{program}\" --tray\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n")
}

pub fn state() -> State {
    let enabled = Command::new("systemctl").args(["is-enabled", UNIT]).output().is_ok_and(|o| o.stdout.trim_ascii() == b"enabled");
    if enabled { State::On } else { State::Off }
}

pub fn set(on: bool) -> io::Result<()> {
    let file = window_file();
    if !on {
        as_root(REMOVE, &[UNIT_FILE], "")?;
        return match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let (user, program) = (user()?, program()?);
    // SAFETY: only asks.
    let id = unsafe { libc::getuid() };
    let home = env::var("HOME").map_err(io::Error::other)?;
    as_root(INSTALL, &[&user, UNIT_FILE, &login_screen(&user), MARK], &unit(&user, &home, id, &wayland(id), &program))?;
    // The agent works without its icon.
    let shown = fs::create_dir_all(file.parent().unwrap_or(Path::new("/"))).and_then(|()| fs::write(&file, window(&program)));
    if let Err(error) = shown {
        tracing::warn!(target: "autostart", %error, "there will be no icon beside the clock");
    }
    Ok(())
}

pub fn place() -> String {
    format!("{UNIT_FILE}\n{}", window_file().display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_may_have_signs() {
        let unit = unit("ada", "/home/ada", 1000, "wayland-1", Path::new("/opt/My $Agent 5%"));
        assert!(unit.contains("\nExecStart=\"/opt/My $$Agent 5%%\" --headless\n") && unit.contains("/run/user/1000/bus"));
        assert!(window(Path::new("/opt/My Agent")).contains("\nExec=\"/opt/My Agent\" --tray\n"));
        assert!(login_screen("ada").contains(MARK));
    }

    /// The scripts are at least ones a shell understands.
    #[test]
    fn the_scripts_can_be_read() {
        for script in [INSTALL, REMOVE, &login_screen("ada")] {
            assert!(Command::new("sh").args(["-n", "-c", script]).status().unwrap().success());
        }
    }
}
