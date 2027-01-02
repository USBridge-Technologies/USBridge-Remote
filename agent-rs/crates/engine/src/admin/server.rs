//! Where the window asks: a named pipe on Windows, a socket elsewhere.

use std::{io, path::{Path, PathBuf}};

use axum::Router;

use crate::serve;

pub struct Server {
    listener: platform::Listener,
    path: PathBuf,
}

impl Server {
    pub fn bind(path: &Path) -> io::Result<Self> {
        Ok(Self { listener: platform::listen(path)?, path: path.to_owned() })
    }

    pub async fn run(mut self, router: Router) {
        loop {
            match platform::accept(&mut self.listener, &self.path).await {
                Ok(stream) => drop(tokio::spawn(serve::connection(stream, router.clone(), None))),
                Err(error) => {
                    tracing::warn!(target: "admin", %error, "the window could not be answered");
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            }
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::{io, path::Path, ptr};

    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
    use windows_sys::{Win32::{Foundation::LocalFree, Security::{Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1}, SECURITY_ATTRIBUTES}}, w};

    pub type Listener = NamedPipeServer;

    fn create(path: &Path, first: bool) -> io::Result<NamedPipeServer> {
        let mut attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: ptr::null_mut(), bInheritHandle: 0 };
        // The system, administrators, and whoever sits at the computer: the
        // engine may be a service while the window is the user's.
        // SAFETY: the text ends with zero and the result has a valid place.
        let made = unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)"), SDDL_REVISION_1, &raw mut attributes.lpSecurityDescriptor, ptr::null_mut()) };
        if made == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the attributes are whole and live until after the call.
        let pipe = unsafe { ServerOptions::new().first_pipe_instance(first).create_with_security_attributes_raw(path, (&raw mut attributes).cast()) };
        // SAFETY: the system made it for us to free.
        unsafe { LocalFree(attributes.lpSecurityDescriptor) };
        pipe
    }

    pub fn listen(path: &Path) -> io::Result<Listener> {
        create(path, true)
    }

    /// There is always a free end for the next caller.
    pub async fn accept(listener: &mut Listener, path: &Path) -> io::Result<NamedPipeServer> {
        if let Err(error) = listener.connect().await {
            *listener = create(path, false)?;
            return Err(error);
        }
        let next = create(path, false)?;
        Ok(std::mem::replace(listener, next))
    }
}

#[cfg(unix)]
mod platform {
    use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};

    use tokio::net::{UnixListener, UnixStream};

    pub type Listener = UnixListener;

    pub fn listen(path: &Path) -> io::Result<Listener> {
        // Left by an engine that was killed; a running one holds the lock.
        let _ = fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    }

    pub async fn accept(listener: &mut Listener, _path: &Path) -> io::Result<UnixStream> {
        listener.accept().await.map(|(stream, _)| stream)
    }
}
