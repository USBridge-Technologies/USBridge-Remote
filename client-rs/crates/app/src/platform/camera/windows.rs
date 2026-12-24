//! The camera through Media Foundation.

use std::slice;

use slint::Rgb8Pixel;
use windows::{
    Win32::{
        Foundation::E_ACCESSDENIED,
        Media::MediaFoundation::*,
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
    },
    core::{Error, Result},
};

use crate::platform::Picture;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Enough to read a code from an arm's length, and quick to look through.
const WANTED: i64 = 1280 * 720;

/// Media Foundation, on this thread.
struct Running;

impl Running {
    fn start() -> Result<Self> {
        // SAFETY: undone by `drop`, on the same thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            MFStartup(MF_VERSION, MFSTARTUP_LITE).inspect_err(|_| CoUninitialize())?;
        }
        Ok(Self)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: started by `start`.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// Turned off when dropped.
struct Camera(IMFMediaSource);

impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: a live object.
        let _ = unsafe { self.0.Shutdown() };
    }
}

pub fn watch(see: &mut dyn FnMut(Picture) -> bool) -> std::result::Result<(), String> {
    let running = Running::start().map_err(explain)?;
    let Some(camera) = first_camera().map_err(explain)? else { return Err("No camera was found on this computer.".into()) };
    let reader = reader(&camera.0).map_err(explain)?;
    let result = pictures(&reader, see).map_err(explain);
    drop((reader, camera, running));
    match result {
        Ok(true) => Err("The camera was disconnected.".into()),
        other => other.map(drop),
    }
}

fn explain(error: Error) -> String {
    tracing::warn!(target: "app", %error, "the camera does not work");
    match error.code() {
        E_ACCESSDENIED => "Allow desktop apps to use the camera in the privacy settings of Windows.".into(),
        MF_E_HW_MFT_FAILED_START_STREAMING | MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED => "Another app is using the camera.".into(),
        MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED => "The camera was disconnected.".into(),
        _ => format!("The camera could not be used: {}", error.message()),
    }
}

/// The first one that opens.
fn first_camera() -> Result<Option<Camera>> {
    let (mut list, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: the list holds `count` objects, which are moved out before its
    // memory is given back.
    let found: Vec<IMFActivate> = unsafe {
        let mut wanted = None;
        MFCreateAttributes(&mut wanted, 1)?;
        let wanted = wanted.expect("created");
        wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        MFEnumDeviceSources(&wanted, &mut list, &mut count)?;
        if list.is_null() {
            return Ok(None);
        }
        let found = slice::from_raw_parts_mut(list, count as usize).iter_mut().filter_map(Option::take).collect();
        CoTaskMemFree(Some(list.cast()));
        found
    };
    let mut failed = None;
    for camera in found {
        // SAFETY: a live object.
        match unsafe { camera.ActivateObject::<IMFMediaSource>() } {
            Ok(source) => return Ok(Some(Camera(source))),
            Err(error) => failed = Some(error),
        }
    }
    failed.map_or(Ok(None), Err)
}

/// Turns whatever the camera sends into plain pixels.
fn converting() -> Result<IMFAttributes> {
    let mut options = None;
    // SAFETY: plain calls with live objects.
    unsafe {
        MFCreateAttributes(&mut options, 1)?;
        let options = options.expect("created");
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        Ok(options)
    }
}

fn reader(source: &IMFMediaSource) -> Result<IMFSourceReader> {
    // SAFETY: plain calls with live objects.
    unsafe {
        let reader = MFCreateSourceReaderFromMediaSource(source, &converting()?)?;
        let offered = (0..).map_while(|i| reader.GetNativeMediaType(VIDEO, i).ok());
        // Near the wanted size; of those, the most pictures in a second.
        let best = offered.min_by_key(|kind| {
            let (width, height) = pair(kind.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
            let (frames, seconds) = pair(kind.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
            ((i64::from(width) * i64::from(height) - WANTED).abs(), -i64::from(frames / seconds.max(1)))
        });
        if let Some(kind) = best {
            reader.SetCurrentMediaType(VIDEO, None, &kind)?;
        }
        Ok(reader)
    }
}

fn pair(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

/// Whether the pictures ended by themselves.
fn pictures(reader: &IMFSourceReader, see: &mut dyn FnMut(Picture) -> bool) -> Result<bool> {
    // SAFETY: plain calls with live objects.
    unsafe {
        let plain = MFCreateMediaType()?;
        plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        plain.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(VIDEO, None, &plain)?;
    }
    loop {
        let (mut flags, mut sample) = (0, None);
        // SAFETY: the pointers live through the call.
        unsafe { reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return Ok(true);
        }
        // None while the camera warms up.
        let Some(sample) = sample else { continue };
        if !see(picture(reader, &sample)?) {
            return Ok(false);
        }
    }
}

fn picture(reader: &IMFSourceReader, sample: &IMFSample) -> Result<Picture> {
    // SAFETY: the buffer stays locked while its bytes are read, and only
    // whole rows inside of it are.
    unsafe {
        let kind = reader.GetCurrentMediaType(VIDEO)?;
        let (width, height) = pair(kind.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let row = width as usize * 4;
        // Negative: the last row comes first.
        let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(row as i32, |s| s as i32);
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut bytes, mut length) = (std::ptr::null_mut(), 0);
        buffer.Lock(&mut bytes, None, Some(&mut length))?;
        let bytes = slice::from_raw_parts(bytes, length as usize);
        let picture = pixels(bytes, width, height, stride);
        buffer.Unlock()?;
        picture.ok_or_else(|| MF_E_BUFFERTOOSMALL.into())
    }
}

/// From rows of blue, green, red and nothing.
fn pixels(bytes: &[u8], width: u32, height: u32, stride: i32) -> Option<Picture> {
    let (row, step) = (width as usize * 4, stride.unsigned_abs() as usize);
    if row == 0 || step < row {
        return None;
    }
    let mut picture = Picture::new(width, height);
    for (y, line) in picture.make_mut_slice().chunks_exact_mut(width as usize).enumerate() {
        let at = step * if stride < 0 { height as usize - 1 - y } else { y };
        for (pixel, from) in line.iter_mut().zip(bytes.get(at..at + row)?.chunks_exact(4)) {
            *pixel = Rgb8Pixel::new(from[2], from[1], from[0]);
        }
    }
    Some(picture)
}

#[cfg(test)]
mod tests {
    use windows::core::HSTRING;

    use super::*;

    #[test]
    fn rows_come_in_either_order() {
        // Two rows of one pixel, with four bytes to spare in each.
        let bytes = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0, 9, 9, 9, 9];
        let (first, second) = (Rgb8Pixel::new(3, 2, 1), Rgb8Pixel::new(6, 5, 4));
        assert_eq!(pixels(&bytes, 1, 2, 8).unwrap().as_slice(), [first, second]);
        assert_eq!(pixels(&bytes, 1, 2, -8).unwrap().as_slice(), [second, first]);
        assert!(pixels(&bytes, 1, 3, 8).is_none(), "cut short");
    }

    /// A recording takes the same way as a camera: `USBRIDGE_QR_VIDEO` is one.
    #[test]
    #[ignore = "needs a recording"]
    fn a_code_is_read_from_a_recording() {
        let path = std::env::var("USBRIDGE_QR_VIDEO").unwrap();
        let _running = Running::start().unwrap();
        let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path), &converting().unwrap()) }.unwrap();
        let (mut seen, mut code) = (0, None);
        pictures(&reader, &mut |picture| {
            seen += 1;
            code = super::super::read_code(&picture);
            code.is_none()
        })
        .unwrap();
        println!("{seen} pictures, {code:?}");
        assert!(code.is_some_and(|c| c.starts_with("usbridge://connect")));
    }
}
