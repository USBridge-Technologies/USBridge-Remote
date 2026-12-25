//! MIDI inputs through winmm, as every music program on Windows sees them.

use std::{
    collections::HashMap,
    ffi::c_void,
    ptr,
    sync::{atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, RecvTimeoutError, SyncSender}},
    time::Duration,
};

use windows_sys::Win32::Media::{
    Audio::{
        CALLBACK_FUNCTION, HMIDIIN, MIDIHDR, MIDIINCAPSW, midiInAddBuffer, midiInClose, midiInGetDevCapsW, midiInGetNumDevs, midiInOpen, midiInPrepareHeader, midiInReset, midiInStart, midiInStop,
        midiInUnprepareHeader,
    },
    MM_MIM_DATA, MM_MIM_LONGDATA, MM_MIM_LONGERROR,
};

use super::{Capture, CaptureError, Input, Piece, Sink};

/// Limelight.h: LI_MIDI_MAX_CHUNK.
const LARGEST: usize = 128;
const LONG_BUFFERS: usize = 4;
const LONG_BUFFER: usize = 1024;
/// Messages winmm may be ahead by.
const QUEUE: usize = 1024;
const STOP_WAIT: Duration = Duration::from_millis(100);
/// A KVM's own port: the machine would hear itself.
const OWN_PORT: &str = "MIDI function";
const HEADER_SIZE: u32 = size_of::<MIDIHDR>() as u32;

/// Numbers shift as ports come and go, so an id is the name and which one of
/// that name it is.
fn named(names: impl IntoIterator<Item = String>) -> Vec<Input> {
    let mut seen = HashMap::new();
    let port = |name: String| {
        let before = seen.entry(name.clone()).or_insert(0);
        let id = format!("{name}#{before}");
        *before += 1;
        Input { id, name: if *before == 1 { name } else { format!("{name} {before}") } }
    };
    names.into_iter().map(port).collect()
}

/// All ports, each at its number.
fn ports() -> Vec<Input> {
    // SAFETY: asks for a number.
    let count = unsafe { midiInGetNumDevs() };
    named((0..count).map(|number| {
        // SAFETY: plain numbers, for which zeros are fine.
        let mut about: MIDIINCAPSW = unsafe { std::mem::zeroed() };
        // SAFETY: the size is that of the struct.
        unsafe { midiInGetDevCapsW(number as usize, &mut about, size_of::<MIDIINCAPSW>() as u32) };
        // Packed: copied before it is looked at.
        let name = about.szPname;
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        match String::from_utf16_lossy(&name[..end]).trim() {
            "" => format!("MIDI {number}"),
            name => name.to_owned(),
        }
    }))
}

pub fn inputs() -> Vec<Input> {
    ports().into_iter().filter(|p| !p.name.contains(OWN_PORT)).collect()
}

/// How many of the three bytes of a short message count.
fn length(status: u8) -> usize {
    match status {
        0..0x80 => 0,
        0xC0..0xE0 | 0xF1 | 0xF3 => 2,
        0xF4.. => 1,
        _ => 3,
    }
}

enum Heard {
    Short(u32),
    /// The driver is done with this buffer; whether it holds a message.
    Long { buffer: usize, whole: bool },
}

/// Runs on a thread of winmm, where nothing of winmm may be called.
unsafe extern "system" fn hear(_: HMIDIIN, message: u32, queue: usize, first: usize, _: usize) {
    let heard = match message {
        MM_MIM_DATA => Heard::Short(first as u32),
        MM_MIM_LONGDATA | MM_MIM_LONGERROR => Heard::Long { buffer: first, whole: message == MM_MIM_LONGDATA },
        _ => return,
    };
    // SAFETY: the port keeps its queue until after it is closed.
    let queue = unsafe { &*(queue as *const SyncSender<Heard>) };
    // Rather lose one than hold up winmm.
    let _ = queue.try_send(heard);
}

struct Port {
    handle: HMIDIIN,
    heard: Receiver<Heard>,
    /// winmm keeps pointers into these, so they never grow.
    headers: Vec<MIDIHDR>,
    _buffers: Vec<[u8; LONG_BUFFER]>,
    _queue: Box<SyncSender<Heard>>,
}

impl Port {
    fn open(id: &str) -> Result<Self, CaptureError> {
        let number = ports().iter().position(|p| p.id == id).ok_or(CaptureError::Gone)?;
        let (queue, heard) = mpsc::sync_channel(QUEUE);
        let queue = Box::new(queue);
        let mut handle: HMIDIIN = ptr::null_mut();
        // SAFETY: the callback has the form winmm asks for, and the queue has a
        // fixed place.
        let result = unsafe { midiInOpen(&mut handle, number as u32, hear as *const c_void as usize, &raw const *queue as usize, CALLBACK_FUNCTION) };
        if result != 0 {
            return Err(CaptureError::Failed(format!("another program may be using it (MIDI error {result})")));
        }
        let mut buffers = vec![[0u8; LONG_BUFFER]; LONG_BUFFERS];
        let headers = buffers.iter_mut().map(|buffer| {
            // SAFETY: plain numbers and pointers, for which zeros are fine.
            let mut header: MIDIHDR = unsafe { std::mem::zeroed() };
            (header.lpData, header.dwBufferLength) = (buffer.as_mut_ptr(), LONG_BUFFER as u32);
            header
        });
        let mut port = Self { handle, heard, headers: headers.collect(), _buffers: buffers, _queue: queue };
        for header in &mut port.headers {
            // SAFETY: open, and the header and its buffer stay where they are.
            unsafe {
                midiInPrepareHeader(handle, header, HEADER_SIZE);
                midiInAddBuffer(handle, header, HEADER_SIZE);
            }
        }
        // SAFETY: open.
        match unsafe { midiInStart(handle) } {
            0 => Ok(port),
            error => Err(CaptureError::Failed(format!("MIDI error {error}"))),
        }
    }

    fn pass_on(&mut self, heard: Heard, send: &mut Sink) {
        match heard {
            Heard::Short(message) => {
                let bytes = message.to_le_bytes();
                let length = length(bytes[0]);
                if length > 0 {
                    send(Piece::Midi(&bytes[..length]));
                }
            }
            Heard::Long { buffer, whole } => {
                let Some(header) = self.headers.iter_mut().find(|h| &raw const **h as usize == buffer) else { return };
                let recorded = (header.dwBytesRecorded as usize).min(LONG_BUFFER);
                // SAFETY: winmm has given the buffer back, and it is as long.
                let data = unsafe { std::slice::from_raw_parts(header.lpData, recorded) };
                for part in data.chunks(LARGEST).filter(|_| whole) {
                    send(Piece::Midi(part));
                }
                header.dwBytesRecorded = 0;
                // SAFETY: still prepared.
                unsafe { midiInAddBuffer(self.handle, header, HEADER_SIZE) };
            }
        }
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        // SAFETY: open. Resetting gives the buffers back, and nothing calls
        // back after closing.
        unsafe {
            midiInStop(self.handle);
            midiInReset(self.handle);
            for header in &mut self.headers {
                midiInUnprepareHeader(self.handle, header, HEADER_SIZE);
            }
            midiInClose(self.handle);
        }
    }
}

pub fn start(id: String, mut send: Sink) -> Result<Capture, CaptureError> {
    Capture::spawn("midi", move || Port::open(&id), move |mut port, stop: &AtomicBool| {
        while !stop.load(Ordering::Acquire) {
            match port.heard.recv_timeout(STOP_WAIT) {
                Ok(heard) => port.pass_on(heard, &mut send),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_of_one_name_are_told_apart() {
        let ports = named(["Keys", "Pads", "Keys"].map(String::from));
        let shown: Vec<_> = ports.iter().map(|p| (p.id.as_str(), p.name.as_str())).collect();
        assert_eq!(shown, [("Keys#0", "Keys"), ("Pads#0", "Pads"), ("Keys#1", "Keys 2")]);
    }

    #[test]
    fn a_short_message_has_the_length_of_its_status() {
        // A note, a program, a pressure, a song position, a clock, a stray byte.
        assert_eq!([0x90, 0xC1, 0xD0, 0xF2, 0xF8, 0x40].map(length), [3, 2, 2, 3, 1, 0]);
    }
}
