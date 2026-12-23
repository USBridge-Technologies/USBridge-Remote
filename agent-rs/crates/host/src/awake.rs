//! macOS: a display that sleeps cannot be captured, and a Mac asleep cannot
//! be reached.

/// As long as this program runs.
pub fn stay() {
    #[cfg(target_os = "macos")]
    {
        let done = std::process::Command::new("caffeinate").args(["-d", "-i", "-s", "-w", &std::process::id().to_string()]).spawn();
        match done {
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(error) => tracing::warn!(target: "host", %error, "this Mac may fall asleep during a stream"),
        }
    }
}
