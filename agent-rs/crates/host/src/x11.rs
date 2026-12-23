//! Linux: what a desktop of X11 leaves undone after somebody logged in.

use std::{env, fs, io::Write, os::unix::fs::{MetadataExt, OpenOptionsExt}, path::{Path, PathBuf}, process::Command};

/// The streamer finds here how to look at the screen; the login screen writes
/// it first.
const FOLDER: &str = "/run/usbridge-agent";

#[derive(Debug, Default, PartialEq)]
pub struct Session {
    display: String,
    key: PathBuf,
    id: String,
}

fn session(environment: &str) -> Option<Session> {
    let get = |name: &str| environment.split('\0').find_map(|v| v.strip_prefix(name)?.strip_prefix('=')).unwrap_or_default();
    let found = Session { display: get("DISPLAY").into(), key: get("XAUTHORITY").into(), id: get("XDG_SESSION_ID").into() };
    (!found.display.is_empty() && !found.key.as_os_str().is_empty()).then_some(found)
}

fn on_screen(id: &str) -> bool {
    id.is_empty() || Command::new("loginctl").args(["show-session", id, "-p", "Active", "--value"]).output().is_ok_and(|o| o.stdout.trim_ascii() == b"yes")
}

/// The desktop of this user, if it is the one people see. The agent may have
/// been there before it, so its own environment does not tell.
fn find() -> Option<Session> {
    // SAFETY: only asks.
    let me = unsafe { libc::getuid() };
    let mine = fs::read_dir("/proc").ok()?.flatten().filter(|p| p.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()) && p.metadata().is_ok_and(|m| m.uid() == me));
    let mut asked: Vec<(String, bool)> = Vec::new();
    mine.filter_map(|p| session(&String::from_utf8_lossy(&fs::read(p.path().join("environ")).ok()?))).filter(|s| s.key.is_file()).find(|s| {
        if let Some((_, known)) = asked.iter().find(|(id, _)| *id == s.id) {
            return *known;
        }
        let shown = on_screen(&s.id);
        asked.push((s.id.clone(), shown));
        shown
    })
}

fn tell(session: &Session, folder: &Path) -> std::io::Result<()> {
    let write = |name: &str, new: &[u8]| {
        let file = folder.join(name);
        if fs::read(&file).is_ok_and(|old| old.trim_ascii_end() == new.trim_ascii_end()) {
            return Ok(());
        }
        fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(file)?.write_all(new)
    };
    write("greeter-xauth", &fs::read(&session.key)?)?;
    write("greeter-display", session.display.as_bytes())
}

/// Outputs with a monitor that shows nothing, and the modes to try, the best
/// first: those somebody added by hand may not work.
fn dark(xrandr: &str) -> Vec<(&str, Vec<&str>)> {
    struct Output<'a> {
        name: &'a str,
        /// Or not connected.
        lit: bool,
        /// Whether it was added by hand, its size and name.
        modes: Vec<(bool, u64, &'a str)>,
    }
    let mut outputs: Vec<Output> = Vec::new();
    for line in xrandr.lines() {
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { continue };
        if !line.starts_with([' ', '\t']) {
            outputs.push(Output { name: first, lit: words.next() != Some("connected"), modes: Vec::new() });
        } else if let Some(output) = outputs.last_mut()
            && let Some((width, height)) = first.split_once('x')
            && let (Ok(width), Ok(height)) = (width.parse::<u64>(), height.split('_').next().unwrap_or_default().parse::<u64>())
        {
            output.lit |= line.contains('*');
            output.modes.push((first.contains('_'), width * height, first));
        }
    }
    outputs.into_iter().filter(|o| !o.lit && !o.modes.is_empty()).map(|Output { name, mut modes, .. }| {
        modes.sort_by_key(|(by_hand, size, _)| (*by_hand, std::cmp::Reverse(*size)));
        (name, modes.into_iter().map(|(.., mode)| mode).collect())
    }).collect()
}

fn light_up(session: &Session) {
    let xrandr = |args: &[&str]| Command::new("xrandr").args(args).env("DISPLAY", &session.display).env("XAUTHORITY", &session.key).output();
    let Ok(all) = xrandr(&["--query"]) else { return };
    for (output, modes) in dark(&String::from_utf8_lossy(&all.stdout)) {
        tracing::info!(target: "x11", output, "a monitor shows nothing; switching it on");
        if !modes.iter().any(|mode| xrandr(&["--output", output, "--mode", mode]).is_ok_and(|o| o.status.success())) {
            let _ = xrandr(&["--output", output, "--auto"]);
        }
    }
}

/// Whether the login screen leaves word for the agent. If not, nobody reads
/// what is written there.
pub fn is_needed() -> bool {
    Path::new(FOLDER).is_dir() && env::var_os("SYSTEMD_EXEC_PID").is_some()
}

/// To be called again and again.
pub fn follow() {
    if let Some(session) = find() {
        if let Err(error) = tell(&session, FOLDER.as_ref()) {
            tracing::debug!(target: "x11", %error, "the streamer does not hear of the desktop");
        }
        light_up(&session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_tells_its_desktop() {
        assert_eq!(session("A=1\0DISPLAY=:1\0XAUTHORITY=/k\0XDG_SESSION_ID=3\0"), Some(Session { display: ":1".into(), key: "/k".into(), id: "3".into() }));
        assert_eq!(session("DISPLAY=:1\0"), None);
    }

    #[test]
    fn a_dark_monitor_is_found() {
        let text = "Screen 0: minimum 8 x 8, current 1920 x 1080\nDP-1 connected primary 1920x1080+0+0\n   1920x1080     60.00*+\nHDMI-1 connected (normal left)\n   2560x1440_60.00 59.9\n   1280x720      60.00\n   1920x1080     60.00 +\nDP-2 disconnected (normal)\n";
        assert_eq!(dark(text), [("HDMI-1", vec!["1920x1080", "1280x720", "2560x1440_60.00"])]);
    }
}
