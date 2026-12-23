//! Linux: rights the user gives the agent for good, so that it need not ask
//! for a password every time.

use std::{fs, io::{self, Write}, process::{Command, Stdio}};

use crate::in_path;

/// A rule of the system that counts for the members of a group.
pub struct Rule {
    pub group: &'static str,
    pub file: &'static str,
    pub text: &'static str,
}

/// `$1` is the user, `$2` the group, `$3` the file; the rule comes in.
const INSTALL: &str = r#"set -e
getent group "$2" >/dev/null || groupadd "$2"
usermod -aG "$2" "$1"
install -d -m 0755 "$(dirname "$3")"
cat >"$3.new"
chmod 0644 "$3.new"
mv "$3.new" "$3""#;

fn id(what: &str) -> io::Result<String> {
    Ok(String::from_utf8_lossy(&Command::new("id").arg(what).output()?.stdout).trim().to_owned())
}

pub(crate) fn user() -> io::Result<String> {
    id("-un")
}

/// Runs a script as the administrator; the system asks for the password.
pub(crate) fn as_root(script: &str, args: &[&str], input: &str) -> io::Result<()> {
    if !in_path("pkexec") {
        return Err(io::Error::new(io::ErrorKind::NotFound, "pkexec is not installed, and nothing else can ask for the password"));
    }
    let mut child = Command::new("pkexec").args(["/bin/sh", "-c", script, "sh"]).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    // It ends at once if the user says no.
    let _ = child.stdin.take().expect("it is piped").write_all(input.as_bytes());
    let done = child.wait_with_output()?;
    match done.status.code() {
        Some(0) => Ok(()),
        Some(126) => Err(io::Error::new(io::ErrorKind::PermissionDenied, "the password was not given")),
        _ => Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())),
    }
}

impl Rule {
    pub fn holds(&self) -> bool {
        fs::read_to_string(self.file).is_ok_and(|rule| rule == self.text) && id("-nG").is_ok_and(|groups| groups.split_whitespace().any(|g| g == self.group))
    }

    pub fn install(&self) -> io::Result<()> {
        if self.holds() {
            return Ok(());
        }
        as_root(INSTALL, &[&user()?, self.group, self.file], self.text)?;
        // A session keeps the groups it began with.
        if self.holds() { Ok(()) } else { Err(io::Error::other("it is allowed now, but counts only after you log out and in again")) }
    }
}
