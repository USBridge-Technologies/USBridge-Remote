use std::{fs, io, path::{Path, PathBuf}, process::Command};

use super::{State, program};

const ENGINE: &str = "io.usbridge.agent";
/// The icon in the menu bar, which only somebody logged in can have.
const WINDOW: &str = "io.usbridge.agent.tray";

fn file(label: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/LaunchAgents").join(format!("{label}.plist"))
}

fn plain(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn agent(label: &str, program: &Path, argument: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{label}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{}</string>
		<string>{argument}</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
</dict>
</plist>
"#, plain(&program.to_string_lossy()))
}

fn launchctl(args: &[&str]) {
    if let Err(error) = Command::new("launchctl").args(args).output() {
        tracing::warn!(target: "autostart", %error, "launchctl does not work");
    }
}

pub fn state() -> State {
    if file(ENGINE).is_file() { State::On } else { State::Off }
}

pub fn set(on: bool) -> io::Result<()> {
    let program = program()?;
    for (label, argument) in [(ENGINE, "--headless"), (WINDOW, "--tray")] {
        let file = file(label);
        let path = file.to_string_lossy();
        if on {
            fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
            fs::write(&file, agent(label, &program, argument))?;
            // A window is open already; its icon comes with the next login.
            if label == ENGINE {
                launchctl(&["load", "-w", &path]);
            }
        } else if file.is_file() {
            launchctl(&["unload", "-w", &path]);
            fs::remove_file(&file)?;
        }
    }
    Ok(())
}

pub fn place() -> String {
    file(ENGINE).display().to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_name_may_have_signs() {
        assert!(super::agent("a", "/A & B/agent".as_ref(), "--tray").contains("<string>/A &amp; B/agent</string>\n\t\t<string>--tray</string>"));
    }
}
