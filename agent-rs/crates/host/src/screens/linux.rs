//! Linux: the plugs of the graphics cards, and what KDE, GNOME and X11 let one
//! do with the monitors.

#[path = "linux_desktop.rs"]
mod desktop;
#[path = "linux_gnome.rs"]
mod gnome;
#[path = "linux_made.rs"]
mod made;

pub(crate) use desktop::is_x11;
pub(super) use made::RULE;

use std::{fs, path::Path, process::Command};

use desktop::{Change, Desktop, Output};

use super::{Area, Monitor, Picture, Plug, Result, ScreenError, Screens};

#[derive(Default)]
pub struct System {}

const CARDS: &str = "/sys/class/drm";

impl Output {
    fn is_ours(&self) -> bool {
        self.name.starts_with("Virtual-") && !plugs(Path::new(CARDS)).iter().any(|p| p.name.ends_with(&format!("-{}", self.name)))
    }
}

/// A made up card has the monitors we make, but the only screen of a virtual
/// machine has the same name.
fn is_made_up(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    name.contains("-Virtual-") && !folder.canonicalize().is_ok_and(|p| p.to_string_lossy().contains("/pci"))
}

fn now() -> Result<Vec<Output>> {
    Desktop::find().map(|(_, all)| all)
}

fn find<'a>(all: &'a [Output], id: &str) -> Result<&'a Output> {
    all.iter().find(|o| o.name == id).ok_or(ScreenError::NotFound)
}

fn size(line: &str) -> Option<(u32, u32)> {
    let (width, height) = line.trim().split_once('x')?;
    // Interlaced ones end in `i`.
    let height = height.trim_end_matches('i');
    Some((width.parse().ok()?, height.parse().ok()?)).filter(|(w, h)| *w > 0 && *h > 0)
}

/// Those with a real monitor.
fn plugs(cards: &Path) -> Vec<Plug> {
    let mut names: Vec<_> = fs::read_dir(cards).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains('-')).collect();
    names.sort();
    names.into_iter().filter_map(|name| {
        let folder = cards.join(&name);
        let read = |file| fs::read_to_string(folder.join(file)).unwrap_or_default();
        if read("status").trim() != "connected" || is_made_up(&folder) {
            return None;
        }
        let mut sizes = Vec::new();
        for size in read("modes").lines().filter_map(size) {
            if !sizes.contains(&size) {
                sizes.push(size);
            }
        }
        (!sizes.is_empty()).then_some(Plug { name, sizes, from_x11: false })
    }).collect()
}

/// ` 0: +*DP-1 2560/597x1440/336+0+0  DP-1`
fn from_x11(list: &str) -> Vec<Plug> {
    let pixels = |text: &str| text.split('/').next()?.parse().ok();
    list.lines().skip(1).filter_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (width, height) = words.get(2)?.split_once('x')?;
        Some(Plug { name: words.last()?.to_string(), sizes: vec![(pixels(width)?, pixels(height)?)], from_x11: true })
    }).collect()
}

/// The part of the X11 screen, or all of it.
fn look(of: Option<Area>) -> Result<Picture> {
    use x11rb::{connection::Connection, protocol::xproto::{ConnectionExt, ImageFormat, ImageOrder}};
    let failed = |e: &dyn std::fmt::Display| ScreenError::from("the screen cannot be seen", e);
    let (x, number) = x11rb::connect(None).map_err(|e| failed(&e))?;
    let (setup, screen) = (x.setup(), &x.setup().roots[number]);
    let whole = Area { x: 0, y: 0, width: screen.width_in_pixels.into(), height: screen.height_in_pixels.into() };
    let wanted = of.unwrap_or(whole);
    // Asking for what is not there gets nothing at all.
    let (left, top) = (wanted.x.clamp(0, whole.width - 1), wanted.y.clamp(0, whole.height - 1));
    let (right, bottom) = ((wanted.x + wanted.width).clamp(left + 1, whole.width), (wanted.y + wanted.height).clamp(top + 1, whole.height));
    let (width, height) = ((right - left) as u16, (bottom - top) as u16);
    let four_bytes = setup.pixmap_formats.iter().any(|f| f.depth == screen.root_depth && f.bits_per_pixel == 32);
    if !four_bytes || screen.root_depth < 24 || setup.image_byte_order != ImageOrder::LSB_FIRST {
        return Err(ScreenError::Unsupported);
    }
    let image = x.get_image(ImageFormat::Z_PIXMAP, screen.root, left as i16, top as i16, width, height, !0).map_err(|e| failed(&e))?.reply().map_err(|e| failed(&e))?;
    super::encode(width.into(), height.into(), &image.data)
}

impl Screens for System {
    fn list(&self) -> Result<Vec<Monitor>> {
        Ok(now()?.into_iter().map(|o| {
            let area = if o.enabled { Area { x: o.pos.x, y: o.pos.y, width: o.size.width, height: o.size.height } } else { Area::default() };
            Monitor {
                ours: o.is_ours(),
                on: o.enabled,
                primary: o.enabled && o.priority == 1,
                output: if o.enabled { o.name.clone() } else { String::new() },
                area,
                size: (area.width as u32, area.height as u32),
                id: o.name.clone(),
                name: o.name,
            }
        }).collect())
    }

    fn set_on(&self, id: &str, on: bool) -> Result<()> {
        let (desktop, all) = Desktop::find()?;
        if find(&all, id)?.enabled == on {
            return Ok(());
        }
        if !on && all.iter().filter(|o| o.enabled).count() == 1 {
            return Err(ScreenError::LastOne);
        }
        desktop.change(&[if on { Change::On(id.into()) } else { Change::Off(id.into()) }])
    }

    fn make_primary(&self, id: &str) -> Result<()> {
        let (desktop, all) = Desktop::find()?;
        let output = find(&all, id)?;
        let primary = Change::Primary(id.into());
        match output {
            Output { enabled: false, .. } => desktop.change(&[Change::On(id.into()), primary]),
            Output { priority: 1, .. } => Ok(()),
            _ => desktop.change(&[primary]),
        }
    }

    fn plugs(&self) -> Vec<Plug> {
        let plugs = plugs(Path::new(CARDS));
        if !plugs.is_empty() {
            return plugs;
        }
        let answer = Command::new("xrandr").arg("--listactivemonitors").output();
        answer.map(|a| from_x11(&String::from_utf8_lossy(&a.stdout))).unwrap_or_default()
    }

    /// On X11 every program may look. On Wayland only the streamer does: the
    /// desktop asks the user each time somebody else wants to.
    fn picture(&self, of: Option<Area>) -> Result<Picture> {
        if !desktop::is_x11() {
            return Err(ScreenError::Unsupported);
        }
        let main = || now().ok()?.into_iter().find(|o| o.enabled && o.priority == 1).map(|o| Area { x: o.pos.x, y: o.pos.y, width: o.size.width, height: o.size.height });
        look(of.or_else(main))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugs_with_a_monitor_are_found() {
        let folder = std::env::temp_dir().join(format!("usbridge-plugs-{}", std::process::id()));
        for (name, status, modes) in [("card1-DP-2", "connected", "2560x1440\n2560x1440\n1920x1080i\n"), ("card1-HDMI-A-1", "disconnected", ""), ("card2-Virtual-1", "connected", "1920x1080\n"), ("card1", "", ""), ("version", "", "")] {
            fs::create_dir_all(folder.join(name)).unwrap();
            fs::write(folder.join(name).join("status"), status).unwrap();
            fs::write(folder.join(name).join("modes"), modes).unwrap();
        }
        let found = plugs(&folder);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(found, [Plug { name: "card1-DP-2".into(), sizes: vec![(2560, 1440), (1920, 1080)], from_x11: false }]);
    }

    #[test]
    fn x11_tells_when_the_card_does_not() {
        let list = "Monitors: 2\n 0: +*DP-1 2560/597x1440/336+0+0  DP-1\n 1: +HDMI-1 1920/480x1080/270+2560+0  HDMI-1\n";
        let found = from_x11(list);
        assert_eq!((found.len(), found[1].name.as_str(), found[0].sizes[0]), (2, "HDMI-1", (2560, 1440)));
    }

    #[test]
    fn kde_tells_what_is_plugged_in() {
        let all = desktop::kde_outputs(br#"{"outputs":[{"id":1,"name":"DP-1","connected":true,"enabled":true,"priority":1,"size":{"width":2560,"height":1440},"pos":{"x":0,"y":0}},{"name":"DP-2","connected":false}],"screen":{}}"#);
        assert_eq!((all.len(), all[0].priority, all[0].size.width), (1, 1, 2560));
        assert!(matches!(find(&all, "DP-2"), Err(ScreenError::NotFound)));
    }

    /// Switches the monitors of the desktop it is started on, which has to have
    /// two: `USBRIDGE_TRY_SCREENS=1`, with `--ignored`, on a desktop made for it.
    #[test]
    #[ignore = "switches monitors"]
    fn a_desktop_does_what_it_is_told() {
        if std::env::var_os("USBRIDGE_TRY_SCREENS").is_none() {
            return;
        }
        let (desktop, before) = Desktop::find().unwrap();
        println!("{desktop:?}: {:?}", System::default().list().unwrap());
        assert_eq!(before.iter().filter(|o| o.enabled).count(), 2);
        let primary = |all: &[Output]| all.iter().find(|o| o.priority == 1).unwrap().name.clone();
        let (first, screens) = (primary(&before), System::default());
        let other = before.iter().find(|o| o.name != first).unwrap().name.clone();

        screens.make_primary(&other).unwrap();
        assert_eq!(primary(&now().unwrap()), other);
        screens.set_on(&other, false).unwrap();
        let alone = now().unwrap();
        assert_eq!((primary(&alone), alone.iter().filter(|o| o.enabled).count()), (first.clone(), 1));
        assert!(matches!(screens.set_on(&first, false), Err(ScreenError::LastOne)));
        // Comes back with it.
        screens.make_primary(&other).unwrap();
        let both = now().unwrap();
        assert_eq!((primary(&both), both.iter().filter(|o| o.enabled).count()), (other.clone(), 2));

        let output = find(&both, &other).unwrap();
        if let Some(mode) = output.modes.iter().find(|m| m.size.width != output.size.width) {
            desktop.change(&[Change::Mode(other.clone(), mode.id.clone())]).unwrap();
            assert_eq!(find(&now().unwrap(), &other).unwrap().size.width, mode.size.width);
        }
        screens.make_primary(&first).unwrap();
        println!("{:?}", screens.list().unwrap());
    }

    /// Looks at the screen of X11, and needs one.
    #[test]
    #[ignore = "needs X11"]
    fn the_screen_of_x11_can_be_seen() {
        let whole = look(None).unwrap();
        assert!(whole.width > 0 && whole.png.starts_with(b"\x89PNG"));
        let part = look(Some(Area { x: whole.width as i32 - 10, y: 5, width: 100, height: 20 })).unwrap();
        assert_eq!((part.width, part.height), (10, 20), "only what is there");
    }
}
