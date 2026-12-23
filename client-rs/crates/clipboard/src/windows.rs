//! Windows. The clipboard belongs to the desktop this program is on.

use std::{ffi::OsString, io, os::windows::ffi::{OsStrExt, OsStringExt}, path::PathBuf, ptr, slice, thread::sleep, time::Duration};

use windows_sys::{Win32::{Foundation::{GlobalFree, HANDLE}, System::{DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData}, Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock}}, UI::Shell::{DROPFILES, DragQueryFileW}}, w};

use super::{Clipboard, Raw, dib};

const DIB: u32 = 8;
const TEXT: u32 = 13;
const FILES: u32 = 15;

#[derive(Default)]
pub struct System {}

/// Open until it goes out of sight.
struct Open;

impl Open {
    /// Another program may have it open for a moment.
    fn new() -> io::Result<Self> {
        for _ in 0..20 {
            // SAFETY: without a window it belongs to this thread.
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            sleep(Duration::from_millis(5));
        }
        Err(io::Error::last_os_error())
    }

    fn get(&self, format: u32) -> Option<HANDLE> {
        // SAFETY: the clipboard is open; the handle stays the system's.
        let handle = unsafe { if IsClipboardFormatAvailable(format) == 0 { ptr::null_mut() } else { GetClipboardData(format) } };
        (!handle.is_null()).then_some(handle)
    }

    fn bytes(&self, format: u32) -> Option<Vec<u8>> {
        let handle = self.get(format)?;
        // SAFETY: the memory is as large as the system says, and locked while
        // it is copied.
        unsafe {
            let start = GlobalLock(handle).cast::<u8>();
            if start.is_null() {
                return None;
            }
            let bytes = slice::from_raw_parts(start, GlobalSize(handle)).to_vec();
            GlobalUnlock(handle);
            Some(bytes)
        }
    }

    fn put(&self, format: u32, bytes: &[u8]) -> io::Result<()> {
        // SAFETY: the memory is as large as asked for. It is the system's as
        // soon as that takes it, and freed here if not.
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let start = if handle.is_null() { ptr::null_mut() } else { GlobalLock(handle).cast::<u8>() };
            if start.is_null() {
                return Err(io::Error::last_os_error());
            }
            ptr::copy_nonoverlapping(bytes.as_ptr(), start, bytes.len());
            GlobalUnlock(handle);
            if SetClipboardData(format, handle).is_null() {
                let error = io::Error::last_os_error();
                GlobalFree(handle);
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: it was opened by this thread.
        unsafe { CloseClipboard() };
    }
}

/// Browsers and newer programs know pictures under this name.
fn png() -> u32 {
    // SAFETY: the name ends with zero.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

fn text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|u| *u != 0).collect();
    String::from_utf16_lossy(&units)
}

fn paths(handle: HANDLE) -> Vec<PathBuf> {
    // SAFETY: the handle is a list of files; the place for a name is as large
    // as the system says.
    unsafe {
        (0..DragQueryFileW(handle, u32::MAX, ptr::null_mut(), 0)).map(|n| {
            let mut name = vec![0; DragQueryFileW(handle, n, ptr::null_mut(), 0) as usize + 1];
            let length = DragQueryFileW(handle, n, name.as_mut_ptr(), name.len() as u32);
            OsString::from_wide(&name[..length as usize]).into()
        }).collect()
    }
}

/// How the system wants a list of files.
fn list(paths: &[PathBuf]) -> Vec<u8> {
    // `pFiles`, the place on the screen, `fNC`, `fWide`.
    let header = [size_of::<DROPFILES>() as u32, 0, 0, 0, 1];
    let names = paths.iter().flat_map(|p| p.as_os_str().encode_wide().chain([0])).chain([0]);
    header.iter().flat_map(|n| n.to_le_bytes()).chain(names.flat_map(u16::to_le_bytes)).collect()
}

impl Clipboard for System {
    fn stamp(&mut self) -> io::Result<u64> {
        // SAFETY: takes nothing.
        Ok(unsafe { GetClipboardSequenceNumber() }.into())
    }

    fn read(&mut self) -> io::Result<Option<Raw>> {
        let open = Open::new()?;
        if let Some(files) = open.get(FILES).map(paths).filter(|f| !f.is_empty()) {
            return Ok(Some(Raw::Files(files)));
        }
        if let Some(png) = open.bytes(png()).filter(|p| !p.is_empty()) {
            return Ok(Some(Raw::Image(png)));
        }
        // Programs like Word copy text and a picture of it.
        if let Some(text) = open.bytes(TEXT).map(|b| text(&b)).filter(|t| !t.is_empty()) {
            return Ok(Some(Raw::Text(text)));
        }
        // Screenshots.
        let picture = open.bytes(DIB);
        drop(open);
        Ok(picture.and_then(|p| dib::to_png(&p)).map(Raw::Image))
    }

    fn write(&mut self, what: &Raw) -> io::Result<()> {
        // Everything is ready before the old content goes.
        let formats = match what {
            Raw::Text(text) => vec![(TEXT, text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())],
            Raw::Image(image) => vec![(png(), image.clone()), (DIB, dib::from_png(image)?)],
            Raw::Files(paths) => vec![(FILES, list(paths))],
        };
        let open = Open::new()?;
        // SAFETY: the clipboard is open.
        if unsafe { EmptyClipboard() } == 0 {
            return Err(io::Error::last_os_error());
        }
        formats.iter().try_for_each(|(format, bytes)| open.put(*format, bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_ends_at_zero() {
        assert_eq!(text(&[b'h', 0, 0x3f, 0x04, 0, 0, b'x', 0]), "hп");
        assert_eq!(text(b""), "");
    }

    #[test]
    fn the_system_understands_the_list() {
        let files = [PathBuf::from(r"C:\a.txt"), PathBuf::from(r"C:\папка\b")];
        let bytes = list(&files);
        // SAFETY: a list like this may be asked without any clipboard.
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(handle).cast(), bytes.len());
            GlobalUnlock(handle);
            assert_eq!(paths(handle), files);
            GlobalFree(handle);
        }
    }
}
