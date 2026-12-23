use std::{env, fs, io};

use super::State;
use crate::{administrator, service};

pub fn state() -> State {
    match (service::is_installed(), service::is_active()) {
        (false, _) => State::Off,
        (true, true) => State::On,
        (true, false) => State::Later,
    }
}

pub fn set(on: bool) -> io::Result<()> {
    let program = env::current_exe()?;
    // The mark of a downloaded file: Windows would ask once more.
    let _ = fs::remove_file(format!("{}:Zone.Identifier", program.display()));
    administrator::run(&program, &[if on { "--install-service" } else { "--uninstall-service" }])
}

pub fn place() -> String {
    format!("Windows service {}", service::NAME)
}
