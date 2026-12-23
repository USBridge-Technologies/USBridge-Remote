//! Windows: the display configuration, which programs older than it do not
//! use. A monitor that is off is plugged in but has no desktop.

#[path = "windows_made.rs"]
mod made;

use std::{io, ptr, thread::sleep, time::{Duration, Instant}};

use windows_sys::Win32::{Devices::Display::*, Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID, POINTL}, Graphics::Gdi::*, UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN}};

use super::{Area, Monitor, Picture, Result, ScreenError, Screens};
use crate::pixels;

const ACTIVE: u32 = 1;
const NO_MODE: u32 = u32::MAX;
/// The virtual display driver the agent uses says it is this.
const OURS: &str = "MTT1337";
/// How long a monitor may take to come on.
const COMES_ON: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct System {}

#[derive(Clone, Default)]
struct Layout {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|u| *u == 0).next().unwrap_or_default())
}

fn check(what: &str, code: u32) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(ScreenError::from(what, io::Error::from_raw_os_error(code as i32))) }
}

fn header<T>(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size_of::<T>() as u32, adapterId: adapter, id }
}

/// The name of a monitor, and the one that stays the same.
fn monitor_names(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(String, String)> {
    let mut names = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, path.targetInfo.adapterId, path.targetInfo.id),
        ..Default::default()
    };
    // SAFETY: the header tells how large the whole is.
    let code = unsafe { DisplayConfigGetDeviceInfo(&raw mut names.header) };
    let device = text(&names.monitorDevicePath);
    (code == 0 && !device.is_empty()).then(|| (text(&names.monitorFriendlyDeviceName), device))
}

/// `\\.\DISPLAY1`.
fn output_name(path: &DISPLAYCONFIG_PATH_INFO) -> String {
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: header::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, path.sourceInfo.adapterId, path.sourceInfo.id),
        ..Default::default()
    };
    // SAFETY: the header tells how large the whole is.
    if unsafe { DisplayConfigGetDeviceInfo(&raw mut name.header) } == 0 { text(&name.viewGdiDeviceName) } else { String::new() }
}

fn is(path: &DISPLAYCONFIG_PATH_INFO, id: &str) -> bool {
    monitor_names(path).is_some_and(|(_, device)| device.eq_ignore_ascii_case(id))
}

fn same(a: LUID, b: LUID) -> bool {
    (a.LowPart, a.HighPart) == (b.LowPart, b.HighPart)
}

fn same_monitor(a: &DISPLAYCONFIG_PATH_INFO, b: &DISPLAYCONFIG_PATH_INFO) -> bool {
    a.targetInfo.id == b.targetInfo.id && same(a.targetInfo.adapterId, b.targetInfo.adapterId)
}

fn same_output(a: &DISPLAYCONFIG_PATH_INFO, b: &DISPLAYCONFIG_PATH_INFO) -> bool {
    a.sourceInfo.id == b.sourceInfo.id && same(a.sourceInfo.adapterId, b.sourceInfo.adapterId)
}

impl Layout {
    /// Every way to connect every monitor.
    fn possible() -> Result<Self> {
        Self::read(QDC_ALL_PATHS)
    }

    /// How it is now.
    fn now() -> Result<Self> {
        Self::read(QDC_ONLY_ACTIVE_PATHS)
    }

    fn read(which: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Self> {
        // It may grow between the two questions.
        for _ in 0..3 {
            let (mut paths, mut modes) = (0, 0);
            // SAFETY: two numbers to fill in.
            check("the monitors cannot be counted", unsafe { GetDisplayConfigBufferSizes(which, &raw mut paths, &raw mut modes) })?;
            let mut layout = Self { paths: vec![Default::default(); paths as usize], modes: vec![Default::default(); modes as usize] };
            // SAFETY: the lists are as long as told.
            let code = unsafe { QueryDisplayConfig(which, &raw mut paths, layout.paths.as_mut_ptr(), &raw mut modes, layout.modes.as_mut_ptr(), ptr::null_mut()) };
            if code != ERROR_INSUFFICIENT_BUFFER {
                check("the monitors cannot be read", code)?;
                layout.paths.truncate(paths as usize);
                layout.modes.truncate(modes as usize);
                return Ok(layout);
            }
        }
        Err(ScreenError::Failed("the monitors keep changing".into()))
    }

    fn apply(&self, flags: SET_DISPLAY_CONFIG_FLAGS) -> Result<()> {
        let modes = if self.modes.is_empty() { ptr::null() } else { self.modes.as_ptr() };
        // SAFETY: the lists are as long as told.
        let code = unsafe { SetDisplayConfig(self.paths.len() as u32, self.paths.as_ptr(), self.modes.len() as u32, modes, SDC_APPLY | flags) };
        check("Windows did not take the change", code as u32)
    }

    /// With places and sizes, as given here.
    fn apply_exactly(&self, keep: bool) -> Result<()> {
        self.apply(SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | if keep { SDC_SAVE_TO_DATABASE } else { 0 })
    }

    fn area(&self, path: &DISPLAYCONFIG_PATH_INFO) -> Option<Area> {
        // SAFETY: any number may be read here; what it means is checked next.
        let mode = self.modes.get(unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize).filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)?;
        // SAFETY: this kind of mode is a source mode.
        let DISPLAYCONFIG_SOURCE_MODE { width, height, position, .. } = unsafe { mode.Anonymous.sourceMode };
        Some(Area { x: position.x, y: position.y, width: width as i32, height: height as i32 })
    }

    fn is_primary(&self, path: &DISPLAYCONFIG_PATH_INFO) -> bool {
        self.area(path).is_some_and(|a| (a.x, a.y) == (0, 0))
    }

    /// The primary screen is the one at the beginning. All move along.
    fn begin_at(&mut self, first: Area) {
        for mode in self.modes.iter_mut().filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE) {
            // SAFETY: this kind of mode is a source mode.
            let POINTL { x, y } = unsafe { &mut mode.Anonymous.sourceMode.position };
            (*x, *y) = (*x - first.x, *y - first.y);
        }
    }

    fn monitors(&self, now: &Self) -> Vec<Monitor> {
        let mut found: Vec<Monitor> = Vec::new();
        for path in self.paths.iter().filter(|p| p.targetInfo.targetAvailable != 0) {
            let Some((name, id)) = monitor_names(path).filter(|(_, id)| !found.iter().any(|m| m.id.eq_ignore_ascii_case(id))) else { continue };
            let mut monitor = Monitor { ours: id.contains(OURS), id, name, ..Default::default() };
            if let Some(active) = now.paths.iter().find(|p| same_monitor(p, path)) {
                let area = now.area(active).unwrap_or_default();
                monitor = Monitor { on: true, output: output_name(active), primary: now.is_primary(active), area, size: (area.width as u32, area.height as u32), ..monitor };
            }
            found.push(monitor);
        }
        found
    }
}

/// A free way to a monitor that is off.
fn way_to(which: impl Fn(&DISPLAYCONFIG_PATH_INFO) -> bool, active: &[DISPLAYCONFIG_PATH_INFO]) -> Result<DISPLAYCONFIG_PATH_INFO> {
    let ways: Vec<_> = Layout::possible()?.paths.into_iter().filter(which).collect();
    let free = ways.iter().find(|p| p.targetInfo.targetAvailable != 0 && !active.iter().any(|a| same_output(a, p)));
    let mut way = *free.ok_or(if ways.is_empty() { ScreenError::NotFound } else { ScreenError::Failed("the graphics card cannot run another monitor".into()) })?;
    way.flags |= ACTIVE;
    way.sourceInfo.Anonymous.modeInfoIdx = NO_MODE;
    way.targetInfo.Anonymous.modeInfoIdx = NO_MODE;
    Ok(way)
}

/// Windows picks the size and place it had before.
fn switch_on(which: impl Fn(&DISPLAYCONFIG_PATH_INFO) -> bool) -> Result<()> {
    let mut paths = Layout::now()?.paths;
    if paths.iter().any(&which) {
        return Ok(());
    }
    paths.push(way_to(which, &paths)?);
    for path in &mut paths {
        path.sourceInfo.Anonymous.modeInfoIdx = NO_MODE;
        path.targetInfo.Anonymous.modeInfoIdx = NO_MODE;
    }
    Layout { paths, modes: Vec::new() }.apply(SDC_TOPOLOGY_SUPPLIED | SDC_ALLOW_PATH_ORDER_CHANGES)
}

fn switch_off(which: impl Fn(&DISPLAYCONFIG_PATH_INFO) -> bool) -> Result<()> {
    let mut layout = Layout::now()?;
    let (off, on): (Vec<_>, Vec<_>) = layout.paths.iter().copied().partition(&which);
    if off.is_empty() {
        return if Layout::possible()?.paths.iter().any(which) { Ok(()) } else { Err(ScreenError::NotFound) };
    }
    // Another takes its place, best one somebody can look at.
    let real = |p: &&DISPLAYCONFIG_PATH_INFO| monitor_names(p).is_some_and(|(_, id)| !id.contains(OURS));
    let next = *on.iter().find(real).or(on.first()).ok_or(ScreenError::LastOne)?;
    if off.iter().any(|p| layout.is_primary(p))
        && let Some(area) = layout.area(&next)
    {
        layout.begin_at(area);
    }
    layout.paths = on;
    layout.apply_exactly(true)
}

impl Screens for System {
    fn list(&self) -> Result<Vec<Monitor>> {
        Ok(Layout::possible()?.monitors(&Layout::now()?))
    }

    fn set_on(&self, id: &str, on: bool) -> Result<()> {
        if on { switch_on(|p| is(p, id)) } else { switch_off(|p| is(p, id)) }
    }

    fn make_primary(&self, id: &str) -> Result<()> {
        switch_on(|p| is(p, id))?;
        let until = Instant::now() + COMES_ON;
        loop {
            let mut layout = Layout::now()?;
            match layout.paths.iter().find(|p| is(p, id)).and_then(|p| layout.area(p)) {
                Some(area) if (area.x, area.y) == (0, 0) => return Ok(()),
                Some(area) => {
                    layout.begin_at(area);
                    return layout.apply_exactly(true);
                }
                None if Instant::now() > until => return Err(ScreenError::NotFound),
                None => sleep(Duration::from_millis(100)),
            }
        }
    }

    fn picture(&self, of: Option<Area>) -> Result<Picture> {
        pixels::real(|| {
            // SAFETY: plain questions about the main screen.
            let main = || unsafe { Area { x: 0, y: 0, width: GetSystemMetrics(SM_CXSCREEN), height: GetSystemMetrics(SM_CYSCREEN) } };
            let area = of.unwrap_or_else(main);
            super::encode(area.width as u32, area.height as u32, &copy(area)?)
        })
    }
}

/// What is there, as blue, green, red and nothing for each pixel.
fn copy(area: Area) -> Result<Vec<u8>> {
    if area.width <= 0 || area.height <= 0 {
        return Err(ScreenError::Failed("the screen has no size".into()));
    }
    let mut pixels = vec![0; area.width as usize * area.height as usize * 4];
    // SAFETY: all that is made is checked and given back, and the buffer has
    // the size the header tells.
    let done = unsafe {
        let screen = GetDC(ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, area.width, area.height);
        let before = SelectObject(memory, bitmap);
        let copied = BitBlt(memory, 0, 0, area.width, area.height, screen, area.x, area.y, SRCCOPY | CAPTUREBLT) != 0;
        SelectObject(memory, before);
        let mut info = BITMAPINFO {
            // Rows from the top have a height below zero.
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: area.width, biHeight: -area.height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() },
            ..Default::default()
        };
        let rows = GetDIBits(memory, bitmap, 0, area.height as u32, pixels.as_mut_ptr().cast(), &raw mut info, DIB_RGB_COLORS);
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(ptr::null_mut(), screen);
        copied && rows == area.height
    };
    if done { Ok(pixels) } else { Err(ScreenError::from("the screen cannot be read", io::Error::last_os_error())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: i32, y: i32) -> DISPLAYCONFIG_MODE_INFO {
        let mode = DISPLAYCONFIG_SOURCE_MODE { width: 1920, height: 1080, position: POINTL { x, y }, ..Default::default() };
        DISPLAYCONFIG_MODE_INFO { infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, Anonymous: DISPLAYCONFIG_MODE_INFO_0 { sourceMode: mode }, ..Default::default() }
    }

    fn path(mode: u32) -> DISPLAYCONFIG_PATH_INFO {
        let mut path = DISPLAYCONFIG_PATH_INFO::default();
        path.sourceInfo.Anonymous.modeInfoIdx = mode;
        path
    }

    #[test]
    fn all_move_when_another_is_the_first() {
        let mut layout = Layout { paths: vec![path(0), path(2), path(NO_MODE)], modes: vec![screen(0, 0), DISPLAYCONFIG_MODE_INFO::default(), screen(1920, -200)] };
        let second = layout.area(&layout.paths[1]).unwrap();
        assert!(layout.is_primary(&layout.paths[0]) && !layout.is_primary(&layout.paths[1]));
        layout.begin_at(second);
        assert!(layout.is_primary(&layout.paths[1]));
        assert_eq!(layout.area(&layout.paths[0]), Some(Area { x: -1920, y: 200, width: 1920, height: 1080 }));
        assert_eq!(layout.area(&layout.paths[2]), None);
    }
}
