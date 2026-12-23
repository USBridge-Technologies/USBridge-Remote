//! Windows: the MttVDD driver has a monitor that is always plugged in and
//! usually off. It has to be told which size it has once it is on.

use std::{ptr, slice};

use base64::{Engine, prelude::BASE64_STANDARD};
use windows_sys::Win32::{Devices::Display::*, Graphics::Gdi::*};

use super::*;
use crate::screens::made::{Changes, Maker, Named, Placed, Shape};

const DRIVER: &str = r"Root\MttVDD";

fn is_ours(path: &DISPLAYCONFIG_PATH_INFO) -> bool {
    monitor_names(path).is_some_and(|(_, id)| id.contains(OURS))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn blank_mode() -> DEVMODEW {
    DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() }
}

fn shapes(output: &str) -> Vec<Shape> {
    let output = wide(output);
    (0..).map_while(|at| {
        let mut mode = blank_mode();
        // SAFETY: the name ends with a zero and the mode tells its size.
        let found = unsafe { EnumDisplaySettingsW(output.as_ptr(), at, &raw mut mode) } != 0;
        found.then_some(Shape { width: mode.dmPelsWidth, height: mode.dmPelsHeight, hz: mode.dmDisplayFrequency })
    }).collect()
}

fn reshape(output: &str, shape: Shape) -> Result<()> {
    let output = wide(output);
    let mode = DEVMODEW { dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY, dmPelsWidth: shape.width, dmPelsHeight: shape.height, dmDisplayFrequency: shape.hz, ..blank_mode() };
    // SAFETY: the name ends with a zero and the mode tells its size.
    match unsafe { ChangeDisplaySettingsExW(output.as_ptr(), &raw const mode, ptr::null_mut(), 0, ptr::null()) } {
        DISP_CHANGE_SUCCESSFUL => Ok(()),
        code => Err(ScreenError::from("the virtual monitor did not take the size", format!("Windows says {code}"))),
    }
}

/// All that were on before go on, and Windows chooses their places.
fn extend() -> Result<()> {
    // SAFETY: no lists are given.
    check("the monitors did not come back", unsafe { SetDisplayConfig(0, ptr::null(), 0, ptr::null(), SDC_APPLY | SDC_TOPOLOGY_EXTEND) } as u32)
}

fn bytes<T: Copy>(list: &[T]) -> String {
    // SAFETY: plain numbers of Windows, without holes.
    BASE64_STANDARD.encode(unsafe { slice::from_raw_parts(list.as_ptr().cast::<u8>(), size_of_val(list)) })
}

fn list<T: Copy + Default>(text: &str) -> Option<Vec<T>> {
    let bytes = BASE64_STANDARD.decode(text).ok().filter(|b| b.len() % size_of::<T>() == 0)?;
    let mut list = vec![T::default(); bytes.len() / size_of::<T>()];
    // SAFETY: both have the same length, and any numbers make a `T`.
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), list.as_mut_ptr().cast::<u8>(), bytes.len()) };
    Some(list)
}

impl Layout {
    fn ours(&self) -> Option<&DISPLAYCONFIG_PATH_INFO> {
        self.paths.iter().find(|p| is_ours(p))
    }

    fn write(&self) -> String {
        format!("{}:{}:{}", self.paths.len(), bytes(&self.paths), bytes(&self.modes))
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, ':').skip(1);
        Some(Self { paths: list(parts.next()?)?, modes: list(parts.next()?)? })
    }

    fn places(&self) -> Vec<Placed> {
        let mut places: Vec<Placed> = Vec::new();
        for path in &self.paths {
            let (name, Some(area)) = (output_name(path), self.area(path)) else { continue };
            if !name.is_empty() && !places.iter().any(|p| p.name == name) {
                places.push(Placed { name, x: area.x, y: area.y });
            }
        }
        places
    }

    fn put(&mut self, places: &[Placed]) {
        for path in &self.paths {
            let name = output_name(path);
            // SAFETY: any number may be read here; what it means is checked next.
            let mode = self.modes.get_mut(unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize).filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE);
            if let (Some(mode), Some(place)) = (mode, places.iter().find(|p| p.name.eq_ignore_ascii_case(&name))) {
                mode.Anonymous.sourceMode.position = POINTL { x: place.x, y: place.y };
            }
        }
    }
}

/// Switches the virtual monitor on and leaves the others where they are.
fn plug_in() -> Result<()> {
    let before = Layout::now()?;
    if before.ours().is_some() {
        return Ok(());
    }
    let primary = before.paths.iter().find(|p| before.is_primary(p)).copied();
    if let Err(error) = switch_on(is_ours) {
        // Some want to be told every place.
        let mut layout = before.clone();
        layout.paths.push(way_to(is_ours, &before.paths)?);
        layout.apply_exactly(false).map_err(|_| error)?;
    }
    let mut now = Layout::now()?;
    let place = primary.and_then(|p| now.paths.iter().find(|n| same_monitor(n, &p)).and_then(|n| now.area(n)));
    match place {
        Some(area) if (area.x, area.y) != (0, 0) => {
            now.begin_at(area);
            now.apply_exactly(false)
        }
        _ => Ok(()),
    }
}

fn pull_out() -> Result<()> {
    let now = Layout::now()?;
    if !now.paths.is_empty() && now.paths.iter().all(is_ours) {
        extend()?;
    }
    match switch_off(is_ours) {
        // Not installed, or the only one there is.
        Err(ScreenError::NotFound | ScreenError::LastOne) => Ok(()),
        done => done,
    }
}

impl Maker for System {
    fn can_make(&self) -> bool {
        (0..).map_while(|at| {
            let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            // SAFETY: the device tells its size.
            (unsafe { EnumDisplayDevicesW(ptr::null(), at, &raw mut device, 0) } != 0).then(|| text(&device.DeviceID))
        }).any(|id| id.eq_ignore_ascii_case(DRIVER))
    }

    fn named(&self) -> Result<Named> {
        let now = Layout::now()?;
        let path = match now.ours() {
            Some(path) => *path,
            None => way_to(is_ours, &now.paths)?,
        };
        Ok(Named { output: output_name(&path), name: monitor_names(&path).unwrap_or_default().0, card: String::new() })
    }

    fn attach(&self, shape: Shape, primary: bool, alone: bool, changes: &mut Changes) -> Result<()> {
        plug_in()?;
        let now = Layout::now()?;
        let path = now.ours().ok_or(ScreenError::Failed("the virtual monitor did not come on".into()))?;
        let output = output_name(path);
        (changes.friendly_name, changes.device_path) = monitor_names(path).unwrap_or_default();
        changes.gdi_name.clone_from(&output);
        let shape = shape.closest(shapes(&output)).ok_or(ScreenError::Failed("the virtual monitor has no sizes: too many in vdd_settings.xml?".into()))?;
        reshape(&output, shape)?;
        changes.mode = shape;
        if primary {
            self.set_made_primary(true, changes)?;
        }
        if alone { self.leave_alone(changes) } else { Ok(()) }
    }

    /// Only until it goes: Windows is not to remember it.
    fn set_made_primary(&self, on: bool, changes: &mut Changes) -> Result<()> {
        let mut now = Layout::now()?;
        if !on {
            let before = std::mem::take(&mut changes.layout);
            let places = now.places();
            let first = before.iter().find(|p| (p.x, p.y) == (0, 0));
            // If that one is gone, Windows has chosen another.
            if first.is_some_and(|f| places.iter().any(|p| p.name.eq_ignore_ascii_case(&f.name))) {
                now.put(&before);
                return now.apply_exactly(false);
            }
            return Ok(());
        }
        let area = now.ours().and_then(|p| now.area(p)).ok_or(ScreenError::NotFound)?;
        if (area.x, area.y) == (0, 0) {
            return Ok(());
        }
        if changes.layout.is_empty() {
            changes.layout = now.places();
        }
        now.begin_at(area);
        now.apply_exactly(false)
    }

    fn leave_alone(&self, changes: &mut Changes) -> Result<()> {
        let now = Layout::now()?;
        let Some(ours) = now.ours().copied() else { return Ok(()) };
        if now.paths.iter().all(is_ours) {
            return Ok(());
        }
        let mut alone = Layout { paths: vec![ours], modes: now.modes.clone() };
        if let Some(area) = now.area(&ours) {
            alone.begin_at(area);
        }
        alone.apply_exactly(false)?;
        if changes.topology.is_empty() {
            changes.topology = now.write();
        }
        Ok(())
    }

    fn bring_back(&self, changes: &mut Changes) -> Result<()> {
        let before = std::mem::take(&mut changes.topology);
        if before.is_empty() {
            return Ok(());
        }
        // A monitor may be gone since.
        Layout::parse(&before).ok_or(ScreenError::NotFound).and_then(|l| l.apply_exactly(false)).or_else(|_| extend())
    }

    fn undo(&self, mut changes: Changes) -> Result<()> {
        // Whatever goes wrong, the virtual one has to go.
        let back = self.bring_back(&mut changes);
        let primary = if changes.layout.is_empty() { Ok(()) } else { self.set_made_primary(false, &mut changes) };
        pull_out().and(back).and(primary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_on_survives_a_file() {
        let mut path = DISPLAYCONFIG_PATH_INFO::default();
        path.targetInfo.id = 7;
        let layout = Layout { paths: vec![path], modes: vec![DISPLAYCONFIG_MODE_INFO { id: 9, ..Default::default() }; 2] };
        let read = Layout::parse(&layout.write()).unwrap();
        assert_eq!((read.paths[0].targetInfo.id, read.modes.len(), read.modes[1].id), (7, 2, 9));
        // As long as the Go agent's.
        assert_eq!((size_of::<DISPLAYCONFIG_PATH_INFO>(), size_of::<DISPLAYCONFIG_MODE_INFO>()), (72, 64));
        assert!(Layout::parse("1:abc").is_none() && Layout::parse("1:AAAA:").is_none());
    }

    /// Looks only.
    #[test]
    fn the_virtual_one_has_a_name_if_it_can_be_made() {
        if System::default().can_make() {
            assert!(!System::default().named().unwrap().name.is_empty());
        }
    }
}
