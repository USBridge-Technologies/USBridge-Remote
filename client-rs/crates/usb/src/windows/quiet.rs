//! A tablet that is given to another computer must not move the pointer here
//! too. Its nodes that do so are switched off meanwhile, which takes an
//! administrator: Windows asks the user, once at the start and once at the
//! end. If the user declines, the tablet simply works here as well.
//!
//! `pnputil` cannot switch such a node on again without a restart of Windows.
//! Taking the mark off it and starting the USB device anew does.
//!
//! What is off is noted in a file, so it comes back even if this app dies.

use std::{fs, io, mem::{size_of, zeroed}, path::{Path, PathBuf}, sync::{Mutex, PoisonError}, thread::JoinHandle};

use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::Threading::WaitForSingleObject,
    UI::{Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW}, WindowsAndMessaging::SW_HIDE},
};

use super::wide;

const PATIENCE_MS: u32 = 90_000;
/// One question to the user at a time.
static TURN: Mutex<()> = Mutex::new(());
/// Those that switch on again.
static RETURNS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

fn system(program: &str) -> String {
    format!(r"{}\System32\{program}", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
}

/// Nothing in them may end the quotes or be replaced.
fn sound(id: &str) -> bool {
    !id.is_empty() && !id.contains(['"', '%', '^', '!', '\r', '\n'])
}

fn switch_off(nodes: &[String]) -> String {
    let tool = system("pnputil.exe");
    nodes.iter().map(|node| format!(r#""{tool}" /disable-device "{node}""#)).collect::<Vec<_>>().join(" & ")
}

fn switch_on(usb: &str, nodes: &[String]) -> String {
    let marks = nodes.iter().map(|node| format!(r#""{}" add "HKLM\SYSTEM\CurrentControlSet\Enum\{node}" /v ConfigFlags /t REG_DWORD /d 0 /f"#, system("reg.exe")));
    marks.chain([format!(r#""{}" /restart-device "{usb}""#, system("pnputil.exe"))]).collect::<Vec<_>>().join(" & ")
}

/// Runs a line as an administrator. The line is not put into a file, which
/// another program could change before the user has agreed.
fn run(line: &str) -> io::Result<()> {
    let (verb, program, line) = (wide("runas"), wide(&system("cmd.exe")), wide(&format!(r#"/d /c "{line}""#)));
    // SAFETY: a structure of numbers and pointers; the texts live until the end.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        (info.lpVerb, info.lpFile, info.lpParameters, info.nShow) = (verb.as_ptr(), program.as_ptr(), line.as_ptr(), SW_HIDE);
        if ShellExecuteExW(&mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        let ended = WaitForSingleObject(info.hProcess, PATIENCE_MS) == WAIT_OBJECT_0;
        CloseHandle(info.hProcess);
        if ended { Ok(()) } else { Err(io::ErrorKind::TimedOut.into()) }
    }
}

fn noted(note: &Path) -> Option<(String, Vec<String>)> {
    let text = fs::read_to_string(note).ok()?;
    let mut lines = text.lines().map(str::to_owned).filter(|l| sound(l));
    Some((lines.next()?, lines.collect()))
}

/// Switches on what an earlier run left off, if anything. May ask the user.
pub fn restore(note: &Path) {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((usb, nodes)) = noted(note) else { return };
    match run(&switch_on(&usb, &nodes)) {
        Ok(()) => {
            let _ = fs::remove_file(note);
            tracing::info!(target: "usb", device = usb, "the tablet works here again");
        }
        Err(error) => tracing::warn!(target: "usb", %error, "the tablet stays off here until the next start"),
    }
}

/// Waits until all that was given back works here again.
pub fn settle() {
    let all = std::mem::take(&mut *RETURNS.lock().unwrap_or_else(PoisonError::into_inner));
    for thread in all {
        let _ = thread.join();
    }
}

/// Off until it is dropped.
pub(crate) struct Quiet {
    note: PathBuf,
    /// The user may take a while to answer.
    work: Option<JoinHandle<bool>>,
}

impl Quiet {
    pub fn start(note: &Path, usb: &str, nodes: Vec<String>) -> Self {
        let (path, usb) = (note.to_owned(), usb.to_owned());
        let work = move || {
            if nodes.is_empty() || !sound(&usb) || !nodes.iter().all(|n| sound(n)) {
                return false;
            }
            restore(&path);
            let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
            // Before, or nobody would know of it after a crash.
            if let Err(error) = fs::write(&path, [vec![usb], nodes.clone()].concat().join("\n")) {
                tracing::warn!(target: "usb", %error, "the tablet works here as well");
                return false;
            }
            match run(&switch_off(&nodes)) {
                Ok(()) => true,
                Err(error) => {
                    tracing::info!(target: "usb", %error, "the tablet works here as well");
                    // Still running, it may switch them off yet.
                    if error.kind() == io::ErrorKind::TimedOut {
                        return true;
                    }
                    let _ = fs::remove_file(&path);
                    false
                }
            }
        };
        Self { note: note.to_owned(), work: std::thread::Builder::new().name("tablet off here".into()).spawn(work).ok() }
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        let (Some(work), note) = (self.work.take(), self.note.clone()) else { return };
        let thread = std::thread::Builder::new().name("tablet on here".into()).spawn(move || {
            if work.join().unwrap_or(true) {
                restore(&note);
            }
        });
        let mut all = RETURNS.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|t| !t.is_finished());
        all.extend(thread);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_quoted() {
        let nodes = [r"HID\VID_056A&PID_0374&COL01\7&1&0&0000".to_owned(), r"HID\VID_056A&PID_0374&COL02\7&1&0&0001".to_owned()];
        let off = switch_off(&nodes);
        assert!(off.contains(r#"" /disable-device "HID\VID_056A&PID_0374&COL01\7&1&0&0000" & ""#));
        let on = switch_on(r"USB\VID_056A&PID_0374\1", &nodes);
        assert_eq!(on.matches("ConfigFlags").count(), 2);
        assert!(on.ends_with(r#"/restart-device "USB\VID_056A&PID_0374\1""#));
        assert!(sound(&nodes[0]) && !sound("a\" & del b") && !sound("%PATH%") && !sound(""));
    }

    #[test]
    fn what_is_noted_is_read_again() {
        let note = std::env::temp_dir().join(format!("usbridge-tablet-{}", std::process::id()));
        fs::write(&note, "USB\\A\nHID\\B\nHID\\C\n").unwrap();
        assert_eq!(noted(&note), Some(("USB\\A".into(), vec!["HID\\B".into(), "HID\\C".into()])));
        fs::remove_file(&note).unwrap();
        assert_eq!(noted(&note), None);
        restore(&note);
    }
}
