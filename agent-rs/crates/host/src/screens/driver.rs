//! What a virtual monitor needs of the system: a driver on Windows, and on
//! Linux the right to use the one of the kernel.

use std::io;

#[cfg(windows)]
mod system {
    use std::{fs, io::Write, os::windows::process::CommandExt, process::Command, time::{Duration, Instant}};

    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    use super::*;
    use crate::screens::real;

    const SETUP: &str = include_str!("install-mttvdd.ps1");
    const SETTINGS: &str = r"C:\VirtualDisplayDriver\vdd_settings.xml";
    const SHOWS_UP: Duration = Duration::from_secs(15);
    /// Asks for the administrator, and hands on how it went.
    const ASK: &str = "$ErrorActionPreference='Stop'; $a='-NoProfile -ExecutionPolicy Bypass -File \"{0}\" -LogPath \"{1}\"' -f $env:USBRIDGE_SETUP,$env:USBRIDGE_LOG; exit (Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList $a).ExitCode";
    const RESTART: &str = "Get-PnpDevice -Class Display | Where-Object { $_.HardwareID -contains 'Root\\MttVDD' } | ForEach-Object { pnputil /restart-device $_.InstanceId }";

    fn powershell(script: &str) -> Command {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]).creation_flags(CREATE_NO_WINDOW);
        command
    }

    pub fn is_ready() -> bool {
        real().can_make()
    }

    pub fn install() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!("usbridge-mttvdd-{}-{}", std::process::id(), std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos()));
        fs::create_dir(&folder)?;
        let (setup, log) = (folder.join("install-mttvdd.ps1"), folder.join("install.log"));
        let run = || {
            let mut file = fs::File::create_new(&setup)?;
            // Without the mark Windows takes it for an old encoding.
            file.write_all(b"\xEF\xBB\xBF")?;
            file.write_all(SETUP.as_bytes())?;
            drop(file);
            powershell(ASK).env("USBRIDGE_SETUP", &setup).env("USBRIDGE_LOG", &log).output()
        };
        let done = run();
        let story = String::from_utf8_lossy(&fs::read(&log).unwrap_or_default()).into_owned();
        let _ = fs::remove_dir_all(&folder);
        if !done?.status.success() {
            tracing::warn!(target: "display", story, "the driver is not installed");
            return Err(io::Error::other("the setup of the virtual display driver was cancelled or failed"));
        }
        let until = Instant::now() + SHOWS_UP;
        while !is_ready() {
            if Instant::now() > until {
                return Err(io::Error::other("the driver is installed, but Windows has to be restarted first"));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    /// Lists of an older setup have fewer sizes and rates. Works only as the
    /// administrator, and leaves alone what somebody wrote by hand.
    pub fn refresh() {
        let Some(new) = fs::read_to_string(SETTINGS).ok().and_then(|old| renewed(&old)) else { return };
        if fs::write(SETTINGS, new).is_ok() {
            let done = powershell(RESTART).output();
            tracing::info!(target: "display", worked = done.is_ok_and(|d| d.status.success()), "the virtual monitor knows more sizes now");
        }
    }

    /// The texts in quotes of a list in the setup.
    fn listed(start: &str) -> Vec<&'static str> {
        let list = SETUP.split_once(start).and_then(|(_, rest)| rest.split_once(')')).map_or("", |(list, _)| list);
        list.split(',').map(|item| item.trim().trim_matches('"')).collect()
    }

    fn renewed(old: &str) -> Option<String> {
        if !old.contains("Written by rust-shine") || old.contains("<g_refresh_rate>1000</g_refresh_rate>") {
            return None;
        }
        let rates: String = listed("$rates = (@(").iter().map(|r| format!("        <g_refresh_rate>{r}</g_refresh_rate>\n")).collect();
        let sizes: String = listed("$modes = @(").iter().filter_map(|s| s.split_once('x')).map(|(w, h)| format!("        <resolution><width>{w}</width><height>{h}</height><refresh_rate>60</refresh_rate></resolution>\n")).collect();
        let put = |text: &str, tag: &str, inside: &str| {
            let (before, rest) = text.split_once(&format!("<{tag}>"))?;
            let (_, after) = rest.split_once(&format!("</{tag}>"))?;
            Some(format!("{before}<{tag}>\n{inside}    </{tag}>{after}"))
        };
        put(&put(old, "global", &rates)?, "resolutions", &sizes)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn an_old_list_gets_the_new_sizes() {
            let old = "<!-- Written by rust-shine -->\n<vdd>\n    <global>\n        <g_refresh_rate>60</g_refresh_rate>\n    </global>\n    <resolutions>\n    </resolutions>\n    <edid/></vdd>";
            let new = renewed(old).unwrap();
            assert!(new.contains("<g_refresh_rate>480</g_refresh_rate>") && new.contains("<width>5120</width><height>1440</height>") && new.ends_with("<edid/></vdd>"));
            assert_eq!(new.matches("<resolution>").count(), 14);
            assert_eq!(new.matches("<g_refresh_rate>").count(), 6);
            assert_eq!(renewed(&new), None, "it is new already");
            assert_eq!(renewed(&old.replace("rust-shine", "me")), None);
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use crate::screens::platform::RULE;

    pub fn is_ready() -> bool {
        RULE.holds()
    }

    pub fn install() -> io::Result<()> {
        RULE.install()
    }

    pub fn refresh() {}
}

/// macOS makes them without asking.
#[cfg(target_os = "macos")]
mod system {
    use super::*;

    pub fn is_ready() -> bool {
        true
    }

    pub fn install() -> io::Result<()> {
        Ok(())
    }

    pub fn refresh() {}
}

pub fn is_ready() -> bool {
    system::is_ready()
}

/// Asks the user. On Windows it also downloads the driver, and its monitor
/// comes on: somebody has to switch it off.
pub fn install() -> io::Result<()> {
    if is_ready() { Ok(()) } else { system::install() }
}

pub fn refresh() {
    system::refresh();
}
