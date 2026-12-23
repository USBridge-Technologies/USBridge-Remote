use std::{env, ffi::{OsString, c_void}, io, mem, os::windows::ffi::OsStrExt, path::Path, ptr, sync::{Arc, OnceLock, mpsc::{Sender, channel}}, thread, time::Duration};

use windows_service::{define_windows_service, service::{Service, ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType, SessionChangeReason}, service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle}, service_dispatcher, service_manager::{ServiceManager, ServiceManagerAccess}};
use windows_sys::{Win32::{Foundation::{CloseHandle, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT, ERROR_NO_TOKEN, ERROR_SERVICE_DOES_NOT_EXIST, HANDLE, WAIT_OBJECT_0}, Security::{DuplicateTokenEx, SecurityIdentification, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY, TokenPrimary, TokenSessionId}, System::{Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock}, JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject}, LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW}, Registry::{HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW, RegSetKeyValueW}, RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken}, SystemServices::MAXIMUM_ALLOWED, Threading::{CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessAsUserW, EVENT_MODIFY_STATE, GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenEventW, OpenProcessToken, PROCESS_INFORMATION, ResetEvent, STARTUPINFOW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent, TerminateProcess, WaitForSingleObject}}}, core::{PCWSTR, w}, s};

use super::{Computer, ENGINE, End, NAME, News, RENEWED, Running, supervise};

const STOP: PCWSTR = w!("Global\\USBridgeAgent-stop");
const ATTENTION: PCWSTR = w!("Global\\USBridgeAgent-attention");
/// An engine takes the virtual monitor away before it ends.
const FAREWELL: Duration = Duration::from_secs(20);

fn failed(error: windows_service::Error) -> io::Error {
    match error {
        windows_service::Error::Winapi(error) => error,
        other => io::Error::other(other),
    }
}

/// Closed when dropped.
struct Handle(HANDLE);

// SAFETY: the system's handles belong to the process, not to a thread.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is open and nobody else's.
        unsafe { CloseHandle(self.0) };
    }
}

/// Of a call that says 0 if it failed.
fn check(result: i32) -> io::Result<()> {
    if result == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Something one program tells another.
struct Signal(Handle);

impl Signal {
    fn new(handle: HANDLE) -> io::Result<Self> {
        if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(Handle(handle))) }
    }

    /// Only for the system and administrators, as is usual for what the
    /// system makes.
    fn create(name: PCWSTR) -> io::Result<Self> {
        // SAFETY: the name is constant.
        Self::new(unsafe { CreateEventW(ptr::null(), 0, 0, name) })
    }

    fn open(name: PCWSTR) -> io::Result<Self> {
        // SAFETY: the name is constant.
        Self::new(unsafe { OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE, 0, name) })
    }

    fn give(&self) -> io::Result<()> {
        // SAFETY: the handle is open.
        check(unsafe { SetEvent(self.0.0) })
    }

    fn wait(&self) -> bool {
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(self.0.0, INFINITE) == WAIT_OBJECT_0 }
    }
}

/// For an engine the service started: returns when it has to end.
pub fn wait_for_stop() -> io::Result<()> {
    if Signal::open(STOP)?.wait() { Ok(()) } else { Err(io::Error::last_os_error()) }
}

pub fn ask_for_attention() -> io::Result<()> {
    Signal::open(ATTENTION)?.give()
}

fn service(access: ServiceAccess) -> io::Result<Service> {
    ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).and_then(|m| m.open_service(NAME, access)).map_err(failed)
}

pub fn is_active() -> bool {
    service(ServiceAccess::QUERY_STATUS).and_then(|s| s.query_status().map_err(failed)).is_ok_and(|s| matches!(s.current_state, ServiceState::Running | ServiceState::StartPending))
}

/// Whether it starts with the computer.
pub fn is_installed() -> bool {
    service(ServiceAccess::QUERY_CONFIG).and_then(|s| s.query_config().map_err(failed)).is_ok_and(|c| c.start_type == ServiceStartType::AutoStart)
}

/// It comes back by itself, also after it ended to make room for a new version.
fn recover(service: &Service) -> io::Result<()> {
    let after = |seconds| ServiceAction { action_type: ServiceActionType::Restart, delay: Duration::from_secs(seconds) };
    let actions = ServiceFailureActions { reset_period: ServiceFailureResetPeriod::After(Duration::from_hours(24)), reboot_msg: None, command: None, actions: Some(vec![after(5), after(5), after(30)]) };
    service.update_failure_actions(actions).map_err(failed)
}

/// Needs an administrator. The service begins with the next start of the
/// computer: until then the agent of the window has the ports.
pub fn install() -> io::Result<()> {
    let info = ServiceInfo {
        name: NAME.into(),
        display_name: "USBridge Agent".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: env::current_exe()?,
        launch_arguments: vec!["--headless".into()],
        dependencies: Vec::new(),
        account_name: None,
        account_password: None,
    };
    let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::QUERY_CONFIG | ServiceAccess::START;
    let service = match service(access) {
        Ok(service) => {
            service.change_config(&info).map_err(failed)?;
            service
        }
        Err(error) if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE).and_then(|m| m.create_service(&info, access)).map_err(failed)?,
        Err(error) => return Err(error),
    };
    service.set_description("Lets you use this computer from others.").map_err(failed)?;
    recover(&service)
}

/// Needs an administrator, too.
pub fn remove() -> io::Result<()> {
    match service(ServiceAccess::STOP | ServiceAccess::DELETE) {
        Ok(service) => {
            // An error if it does not run.
            let _ = service.stop();
            service.delete().map_err(failed)
        }
        Err(error) if error.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Does the work of the service, if the system started the program as one.
/// False if somebody else did.
pub fn run() -> io::Result<bool> {
    match service_dispatcher::start(NAME, entry).map_err(failed) {
        Ok(()) => Ok(true),
        Err(error) if error.raw_os_error() == Some(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT as i32) => Ok(false),
        Err(error) => Err(error),
    }
}

define_windows_service!(entry, main);

fn main(_: Vec<OsString>) {
    if let Err(error) = serve() {
        tracing::error!(target: "service", %error, "it cannot work");
    }
}

fn state(now: ServiceState) -> ServiceStatus {
    let controls_accepted = if now == ServiceState::Running { ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN | ServiceControlAccept::SESSION_CHANGE } else { ServiceControlAccept::empty() };
    let wait_hint = if now == ServiceState::StopPending { FAREWELL + Duration::from_secs(10) } else { Duration::ZERO };
    ServiceStatus { service_type: ServiceType::OWN_PROCESS, current_state: now, controls_accepted, exit_code: ServiceExitCode::NO_ERROR, checkpoint: 0, wait_hint, process_id: None }
}

fn serve() -> io::Result<()> {
    let (tell, news) = channel();
    let (teller, handle) = (tell.clone(), Arc::new(OnceLock::<ServiceStatusHandle>::new()));
    let own = handle.clone();
    let status = service_control_handler::register(NAME, move |control| {
        let new = match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                if let Some(handle) = own.get() {
                    let _ = handle.set_service_status(state(ServiceState::StopPending));
                }
                News::Stop
            }
            ServiceControl::SessionChange(change) if matches!(change.reason, SessionChangeReason::SessionLogon | SessionChangeReason::ConsoleConnect) => News::Session,
            ServiceControl::SessionChange(_) | ServiceControl::Interrogate => return ServiceControlHandlerResult::NoError,
            _ => return ServiceControlHandlerResult::NotImplemented,
        };
        let _ = teller.send(new);
        ServiceControlHandlerResult::NoError
    }).map_err(failed)?;
    let _ = handle.set(status);
    status.set_service_status(state(ServiceState::Running)).map_err(failed)?;
    // Without these it works all the same, only not as well.
    for (what, done) in [("start again by itself", service(ServiceAccess::CHANGE_CONFIG | ServiceAccess::START).and_then(|s| recover(&s))), ("press Ctrl+Alt+Del", allow_attention()), ("hear of Ctrl+Alt+Del", listen(tell))] {
        if let Err(error) = done {
            tracing::warn!(target: "service", %error, "it cannot {what}");
        }
    }
    let end = supervise(&Here::new()?, &news);
    if end == End::Renewed {
        // Not said to have stopped, it counts as failed, and the system starts
        // the program that is there now.
        std::process::exit(RENEWED.into());
    }
    status.set_service_status(state(ServiceState::Stopped)).map_err(failed)
}

fn listen(tell: Sender<News>) -> io::Result<()> {
    let signal = Signal::create(ATTENTION)?;
    thread::spawn(move || while signal.wait() && tell.send(News::Attention).is_ok() {});
    Ok(())
}

/// Windows lets a service press Ctrl+Alt+Del only if its policy says so.
fn allow_attention() -> io::Result<()> {
    const KEY: PCWSTR = w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System");
    const VALUE: PCWSTR = w!("SoftwareSASGeneration");
    const SERVICES: u32 = 1;
    let (mut now, mut size) = (0_u32, size_of::<u32>() as u32);
    // SAFETY: there is room for the number, as told.
    let found = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, KEY, VALUE, RRF_RT_REG_DWORD, ptr::null_mut(), (&raw mut now).cast(), &raw mut size) };
    let now = if found == 0 { now } else { 0 };
    if now & SERVICES != 0 {
        return Ok(());
    }
    let new = now | SERVICES;
    // SAFETY: a number of the size told.
    match unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, KEY, VALUE, REG_DWORD, (&raw const new).cast(), size_of::<u32>() as u32) } {
        0 => Ok(()),
        error => Err(io::Error::from_raw_os_error(error as i32)),
    }
}

/// The computer the service runs on.
struct Here {
    /// The system ends everything in it as soon as the service is gone.
    job: Handle,
    stop: Arc<Signal>,
}

struct Program {
    process: Handle,
    stop: Arc<Signal>,
}

impl Running for Program {
    fn exit_code(&self) -> Option<u8> {
        let mut code = 0;
        // SAFETY: the handle is open.
        let ended = unsafe { WaitForSingleObject(self.process.0, 0) == WAIT_OBJECT_0 && GetExitCodeProcess(self.process.0, &raw mut code) != 0 };
        ended.then(|| code.try_into().unwrap_or(u8::MAX))
    }

    fn stop(&self) {
        let _ = self.stop.give();
        // SAFETY: the handle is open.
        unsafe {
            if WaitForSingleObject(self.process.0, FAREWELL.as_millis() as u32) != WAIT_OBJECT_0 {
                tracing::warn!(target: "service", "the engine does not end by itself");
                TerminateProcess(self.process.0, 1);
            }
        }
    }
}

impl Here {
    fn new() -> io::Result<Self> {
        // SAFETY: plain numbers; zero is a valid value of each. The limits
        // are of the size told, and the handle is checked first.
        unsafe {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Handle(job);
            check(SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32))?;
            Ok(Self { job, stop: Arc::new(Signal::create(STOP)?) })
        }
    }
}

impl Computer for Here {
    fn on_screen(&self) -> Option<u32> {
        // SAFETY: only asks.
        Some(unsafe { WTSGetActiveConsoleSessionId() }).filter(|id| *id != u32::MAX)
    }

    fn start_engine(&self, session: u32) -> io::Result<Box<dyn Running>> {
        // SAFETY: the handle is open. An engine may have ended before it heard.
        unsafe { ResetEvent(self.stop.0.0) };
        let process = start(&own_token(session)?, &["--headless", ENGINE])?;
        // SAFETY: both handles are open.
        check(unsafe { AssignProcessToJobObject(self.job.0, process.0) })?;
        tracing::info!(target: "service", session, "the engine is started");
        Ok(Box::new(Program { process, stop: self.stop.clone() }))
    }

    fn start_window(&self, session: u32) -> io::Result<bool> {
        let mut user = ptr::null_mut();
        // As the user: a window of the system would lend them its rights.
        // SAFETY: there is room for the handle.
        if unsafe { WTSQueryUserToken(session, &raw mut user) } == 0 {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_NO_TOKEN as i32) { Ok(false) } else { Err(error) };
        }
        start(&Handle(user), &["--tray"]).map(|_| true)
    }

    fn press_attention(&self) {
        // SAFETY: the function takes one number and gives nothing back.
        unsafe {
            let library = LoadLibraryExW(w!("sas.dll"), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            match if library.is_null() { None } else { GetProcAddress(library, s!("SendSAS")) } {
                Some(press) => mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(i32)>(press)(0),
                None => tracing::warn!(target: "service", "this Windows cannot press Ctrl+Alt+Del"),
            }
        }
    }
}

/// The rights the service has, in another session.
fn own_token(session: u32) -> io::Result<Handle> {
    let (mut own, mut there) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: there is room for the handles, each is used once it is there,
    // and the number has the size told.
    unsafe {
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ADJUST_DEFAULT | TOKEN_ASSIGN_PRIMARY, &raw mut own))?;
        let own = Handle(own);
        check(DuplicateTokenEx(own.0, MAXIMUM_ALLOWED, ptr::null(), SecurityIdentification, TokenPrimary, &raw mut there))?;
        let there = Handle(there);
        check(SetTokenInformation(there.0, TokenSessionId, (&raw const session).cast(), size_of::<u32>() as u32))?;
        Ok(there)
    }
}

/// How Windows takes the first word of a command apart.
fn command_line(program: &Path, args: &[&str]) -> Vec<u16> {
    let mut line = vec![u16::from(b'"')];
    line.extend(program.as_os_str().encode_wide());
    line.extend(format!("\" {}\0", args.join(" ")).encode_utf16());
    line
}

/// This program, with the rights and in the session of the token.
fn start(token: &Handle, args: &[&str]) -> io::Result<Handle> {
    let mut line = command_line(&env::current_exe()?, args);
    let mut desktop: Vec<u16> = "winsta0\\default\0".encode_utf16().collect();
    // SAFETY: everything pointed to outlives the call, the texts end with a
    // zero, and zero is a valid value of the rest. The surroundings are
    // given back.
    unsafe {
        let mut surroundings: *mut c_void = ptr::null_mut();
        check(CreateEnvironmentBlock(&raw mut surroundings, token.0, 0))?;
        let how = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: desktop.as_mut_ptr(), ..mem::zeroed() };
        let mut new: PROCESS_INFORMATION = mem::zeroed();
        let started = check(CreateProcessAsUserW(token.0, ptr::null(), line.as_mut_ptr(), ptr::null(), ptr::null(), 0, CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW, surroundings, ptr::null(), &raw const how, &raw mut new));
        DestroyEnvironmentBlock(surroundings);
        started?;
        drop(Handle(new.hThread));
        Ok(Handle(new.hProcess))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_may_have_spaces() {
        assert_eq!(String::from_utf16(&command_line(Path::new(r"C:\Program Files\a.exe"), &["--tray", "--x"])).unwrap(), "\"C:\\Program Files\\a.exe\" --tray --x\0");
    }

    #[test]
    fn a_signal_is_heard_once() {
        let name = w!("Local\\USBridgeAgent-test");
        let signal = Signal::create(name).unwrap();
        Signal::open(name).unwrap().give().unwrap();
        assert!(signal.wait());
        // SAFETY: the handle is open.
        assert_ne!(unsafe { WaitForSingleObject(signal.0.0, 0) }, WAIT_OBJECT_0);
        assert!(Signal::open(w!("Local\\USBridgeAgent-nobody")).is_err());
    }
}
