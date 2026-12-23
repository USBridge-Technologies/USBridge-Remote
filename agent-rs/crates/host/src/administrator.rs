//! Windows: starts a program as the administrator. The user is asked.

use std::{io, os::windows::process::CommandExt, path::Path, process::Command};

use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// Quoted the way programs on Windows take it apart. Names of files have no
/// quotation marks there.
fn quoted(args: &[&str]) -> String {
    args.iter().map(|a| format!("\"{}\"", a.trim_end_matches('\\'))).collect::<Vec<_>>().join(" ")
}

/// Waits until it ends.
pub fn run(program: &Path, args: &[&str]) -> io::Result<()> {
    const ASK: &str = "$ErrorActionPreference='Stop'; exit (Start-Process $env:USBRIDGE_RUN -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList $env:USBRIDGE_ARGS).ExitCode";
    let done = Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", ASK])
        .env("USBRIDGE_RUN", program).env("USBRIDGE_ARGS", quoted(args)).creation_flags(CREATE_NO_WINDOW).output()?;
    if done.status.success() { Ok(()) } else { Err(io::Error::other("the administrator did not allow it, or it failed")) }
}
