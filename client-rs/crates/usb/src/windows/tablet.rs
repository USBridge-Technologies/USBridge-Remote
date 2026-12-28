//! Reads the reports of a tablet, which stays with its driver.
//!
//! Under Wacom's driver they come through a collection of its own that any
//! program may read. Without that driver Windows keeps the pen to itself, but
//! tells raw input of it.

use std::{io, mem::{size_of, zeroed}, path::Path, ptr::{null, null_mut}, sync::{Arc, mpsc}, thread::JoinHandle};

use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::{HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_GetCaps},
    Foundation::{CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::{CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile},
    System::{IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED}, Threading::{CreateEventW, GetCurrentThreadId, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects}},
    UI::{
        Input::{GetRawInputData, GetRawInputDeviceInfoW, HRAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICENAME, RIM_TYPEHID, RegisterRawInputDevices},
        WindowsAndMessaging::{CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG, PostThreadMessageW, WM_INPUT, WM_QUIT},
    },
};

use super::{nodes, quiet::Quiet, text, wide};

const VENDOR_PAGES: u16 = 0xff00;
const FAILURES: u32 = 20;

type Sink = Arc<dyn Fn(&[u8]) + Send + Sync>;

struct Handle(HANDLE);
// SAFETY: handles are numbers that any thread may use.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is ours and open.
        unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    fn event() -> io::Result<Self> {
        // SAFETY: an event without a name.
        let event = unsafe { CreateEventW(null(), 1, 0, null()) };
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(event)) }
    }

    /// Without the right to read it can still say what it is.
    fn open(collection: &str, access: u32) -> Option<Self> {
        let path = wide(&nodes::path(collection));
        // SAFETY: `path` ends with a zero.
        let file = unsafe { CreateFileW(path.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED, null_mut()) };
        (file != INVALID_HANDLE_VALUE).then_some(Self(file))
    }

    fn capabilities(&self) -> Option<HIDP_CAPS> {
        // SAFETY: the data is given back, and `caps` is only numbers.
        unsafe {
            let (mut data, mut caps) = (zeroed(), zeroed());
            if !HidD_GetPreparsedData(self.0, &mut data) {
                return None;
            }
            let done = HidP_GetCaps(data, &mut caps) == HIDP_STATUS_SUCCESS;
            HidD_FreePreparsedData(data);
            done.then_some(caps)
        }
    }

    /// Reads reports until `stop` is set or the device is gone.
    fn read(&self, longest: usize, stop: &Self, sink: &Sink) -> io::Result<()> {
        let (ready, mut buffer, mut failures) = (Self::event()?, vec![0; longest], 0);
        loop {
            let mut length = 0;
            // SAFETY: `buffer` and `job` outlive the transfer: it has ended or
            // was taken back, and that waited for, before they go.
            let done = unsafe {
                let mut job: OVERLAPPED = zeroed();
                job.hEvent = ready.0;
                ResetEvent(ready.0);
                if ReadFile(self.0, buffer.as_mut_ptr(), buffer.len() as u32, null_mut(), &mut job) == 0 && GetLastError() != ERROR_IO_PENDING {
                    Err(io::Error::last_os_error())
                } else {
                    let first = WaitForMultipleObjects(2, [stop.0, ready.0].as_ptr(), 0, INFINITE);
                    if first == WAIT_OBJECT_0 {
                        CancelIoEx(self.0, &job);
                        GetOverlappedResult(self.0, &job, &mut length, 1);
                        return Ok(());
                    }
                    if GetOverlappedResult(self.0, &job, &mut length, 1) == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
                }
            };
            match done {
                Ok(()) => {
                    failures = 0;
                    sink(&buffer[..length as usize]);
                }
                Err(error) if failures == FAILURES => return Err(error),
                Err(_) => failures += 1,
            }
        }
    }
}

/// Reads a tablet until it is dropped.
pub struct Reader {
    stop: Arc<Handle>,
    raw: Option<u32>,
    threads: Vec<JoinHandle<()>>,
    _quiet: Option<Quiet>,
}

impl Reader {
    /// `usb` is the id of the device. `sink` gets each report as Windows has
    /// it, the number first. `note` is a file to remember what is off here.
    pub fn start(usb: &str, note: &Path, sink: impl Fn(&[u8]) + Send + Sync + 'static) -> io::Result<Self> {
        let sink: Sink = Arc::new(sink);
        let all = nodes::collections(usb);
        let mut reader = Self { stop: Arc::new(Handle::event()?), raw: None, threads: Vec::new(), _quiet: None };
        let mut read = Vec::new();
        for collection in &all {
            let Some(file) = Handle::open(collection, GENERIC_READ) else { continue };
            let Some(caps) = file.capabilities().filter(|c| c.UsagePage >= VENDOR_PAGES && c.InputReportByteLength > 0) else { continue };
            let (stop, sink) = (reader.stop.clone(), sink.clone());
            reader.threads.push(std::thread::Builder::new().name("tablet".into()).spawn(move || {
                if let Err(error) = file.read(caps.InputReportByteLength.into(), &stop, &sink) {
                    tracing::warn!(target: "usb", %error, "the tablet cannot be read any more");
                }
            })?);
            read.push(collection.clone());
        }
        if read.is_empty() {
            let wanted: Vec<_> = all.iter().filter_map(|c| {
                let caps = Handle::open(c, 0)?.capabilities()?;
                // Mice and keyboards are told of in another way, and belong to the window.
                (!matches!((caps.UsagePage, caps.Usage), (1, 2 | 6))).then(|| (nodes::path(c).to_uppercase(), (caps.UsagePage, caps.Usage)))
            }).collect();
            if wanted.is_empty() {
                return Err(io::ErrorKind::NotFound.into());
            }
            let (raw, thread) = listen(wanted, sink)?;
            reader.raw = Some(raw);
            reader.threads.push(thread);
        } else {
            let others = all.into_iter().filter(|c| !read.contains(c)).collect();
            reader._quiet = Some(Quiet::start(note, usb, others));
        }
        tracing::info!(target: "usb", device = usb, raw = reader.raw.is_some(), "reading the tablet");
        Ok(reader)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: the event and the thread are ours.
        unsafe {
            SetEvent(self.stop.0);
            if let Some(thread) = self.raw {
                PostThreadMessageW(thread, WM_QUIT, 0, 0);
            }
        }
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Has raw input tell of the collections with these paths and usages.
fn listen(wanted: Vec<(String, (u16, u16))>, sink: Sink) -> io::Result<(u32, JoinHandle<()>)> {
    let (ready, started) = mpsc::channel();
    let thread = std::thread::Builder::new().name("tablet".into()).spawn(move || {
        let class = wide("STATIC");
        // SAFETY: a window without looks, of this thread alone.
        let window = unsafe { CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), null()) };
        let mut usages: Vec<_> = wanted.iter().map(|(_, usage)| *usage).collect();
        usages.sort_unstable();
        usages.dedup();
        let register = |flags, target: HWND| {
            let all: Vec<_> = usages.iter().map(|(page, usage)| RAWINPUTDEVICE { usUsagePage: *page, usUsage: *usage, dwFlags: flags, hwndTarget: target }).collect();
            // SAFETY: the number and the size are those of `all`.
            unsafe { RegisterRawInputDevices(all.as_ptr(), all.len() as u32, size_of::<RAWINPUTDEVICE>() as u32) != 0 }
        };
        if window.is_null() || !register(RIDEV_INPUTSINK, window) {
            let _ = ready.send(Err(io::Error::last_os_error()));
            return;
        }
        // SAFETY: asks for a number.
        let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
        let mut known = std::collections::HashMap::new();
        // SAFETY: messages of this thread.
        unsafe {
            let mut message: MSG = zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                if message.message == WM_INPUT
                    && let Some((device, reports)) = input(message.lParam as HRAWINPUT)
                    && *known.entry(device as usize).or_insert_with(|| wanted.iter().any(|(path, _)| *path == name(device).to_uppercase()))
                {
                    reports.data.chunks_exact(reports.length).for_each(|report| sink(report));
                }
                // Raw input wants this, too.
                DispatchMessageW(&message);
            }
            register(RIDEV_REMOVE, null_mut());
            DestroyWindow(window);
        }
    })?;
    let id = started.recv().map_err(io::Error::other)??;
    Ok((id, thread))
}

struct Reports {
    length: usize,
    data: Vec<u8>,
}

/// The reports in a message, and the device they are of.
fn input(from: HRAWINPUT) -> Option<(HANDLE, Reports)> {
    const HEAD: usize = size_of::<RAWINPUTHEADER>();
    let mut size = 0;
    // SAFETY: the first call only asks for the size.
    let buffer = unsafe {
        GetRawInputData(from, RID_INPUT, null_mut(), &mut size, HEAD as u32);
        let mut buffer = vec![0_u8; size as usize];
        let read = GetRawInputData(from, RID_INPUT, buffer.as_mut_ptr().cast(), &mut size, HEAD as u32);
        (read as usize == buffer.len()).then_some(buffer)
    }?;
    // SAFETY: it is that long, and a header is only numbers.
    let head: RAWINPUTHEADER = unsafe { buffer.get(..HEAD)?.as_ptr().cast::<RAWINPUTHEADER>().read_unaligned() };
    let reports = Some(reports(buffer.get(HEAD..)?)?).filter(|_| head.dwType == RIM_TYPEHID)?;
    Some((head.hDevice, reports))
}

/// Their length and number are in front.
fn reports(data: &[u8]) -> Option<Reports> {
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    let (length, count) = (word(0)?, word(4)?);
    let data = data.get(8..8 + length.checked_mul(count)?)?.to_vec();
    (length > 0).then_some(Reports { length, data })
}

fn name(device: HANDLE) -> String {
    let mut length = 0;
    // SAFETY: the first call only asks for the length.
    unsafe {
        GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, null_mut(), &mut length);
        let mut buffer = vec![0_u16; length as usize + 1];
        GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, buffer.as_mut_ptr().cast(), &mut length);
        text(&buffer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_reports_come_at_once() {
        let two = [3, 0, 0, 0, 2, 0, 0, 0, 1, 2, 3, 4, 5, 6, 0, 0];
        let read = reports(&two).unwrap();
        assert_eq!((read.length, read.data), (3, vec![1, 2, 3, 4, 5, 6]));
        assert!(reports(&two[..12]).is_none() && reports(&[0; 8]).is_none() && reports(&[]).is_none());
        assert!(reports(&[0xff; 16]).is_none());
    }
}
