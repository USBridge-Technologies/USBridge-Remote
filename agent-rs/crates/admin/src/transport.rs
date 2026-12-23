//! Reaching the engine on this computer.

use std::{io, path::PathBuf};

use tokio::io::{AsyncRead, AsyncWrite};

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// Where the engine listens. `USBRIDGE_AGENT_SOCKET` names another place.
pub fn default_path() -> PathBuf {
    if let Some(path) = std::env::var_os("USBRIDGE_AGENT_SOCKET") {
        return path.into();
    }
    if cfg!(windows) {
        // One per machine: a user may not reach into the service's folders.
        return r"\\.\pipe\usbridge-agent-admin".into();
    }
    dirs::config_dir().unwrap_or_default().join("usbridge-agent").join("admin.sock")
}

#[cfg(windows)]
pub async fn connect(path: &std::path::Path) -> io::Result<Box<dyn Stream>> {
    use std::time::Duration;

    use tokio::net::windows::named_pipe::ClientOptions;
    use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

    // Between two callers the pipe has no free end for a moment.
    for _ in 0..100 {
        match ClientOptions::new().open(path) {
            Ok(pipe) => return Ok(Box::new(pipe)),
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => tokio::time::sleep(Duration::from_millis(20)).await,
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}

#[cfg(unix)]
pub async fn connect(path: &std::path::Path) -> io::Result<Box<dyn Stream>> {
    Ok(Box::new(tokio::net::UnixStream::connect(path).await?))
}
