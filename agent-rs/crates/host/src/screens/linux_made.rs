//! Linux: a card the kernel makes up (vkms). A rule of the system, written
//! when the user agrees to it, lets the agent switch it. KDE is told what to
//! do with the new monitor; other desktops arrange it as they like.

use std::{fs, io::Write, path::{Path, PathBuf}, process::Stdio, thread::sleep, time::{Duration, Instant}};

use super::*;
use crate::screens::made::{Changes, Maker, Named, Placed, Shape};

pub const GROUP: &str = "usbridge-display";
const RULE_FILE: &str = "/etc/polkit-1/rules.d/49-usbridge-display.rules";
const MODULE: &str = "/sys/module/vkms";
const SHOWS_UP: Duration = Duration::from_secs(5);

/// The same one the Go agent installs, so that nobody is asked twice.
const RULE: &str = r#"polkit.addRule(function(action, subject) {
    if (action.id != "org.freedesktop.policykit.exec") return;
    if (!subject.isInGroup("usbridge-display")) return;
    var prog = action.lookup("program");
    var cmd = action.lookup("command_line") || "";
    if (/^\/(usr\/)?s?bin\/(modprobe|kmod)$/.test(prog) && /^\S+ (-r )?vkms$/.test(cmd)) return polkit.Result.YES;
    if (/^\/(usr\/)?s?bin\/tee$/.test(prog) && /^\S+ \/sys\/class\/drm\/card[0-9]+(-Virtual-[0-9]+\/status|\/uevent)$/.test(cmd)) return polkit.Result.YES;
});
"#;

fn is_allowed() -> bool {
    let in_group = || Command::new("id").arg("-nG").output().is_ok_and(|a| String::from_utf8_lossy(&a.stdout).split_whitespace().any(|g| g == GROUP));
    fs::read_to_string(RULE_FILE).is_ok_and(|rule| rule == RULE) && in_group()
}

/// As the administrator, within the rule.
fn root(args: &[&str], input: &str) -> Result<()> {
    let failed = |why: String| ScreenError::from("the virtual monitor cannot be switched", why);
    let mut child = Command::new("pkexec").args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| failed(e.to_string()))?;
    let _ = child.stdin.take().expect("it is piped").write_all(input.as_bytes());
    let answer = child.wait_with_output().map_err(|e| failed(e.to_string()))?;
    if answer.status.success() { Ok(()) } else { Err(failed(String::from_utf8_lossy(&answer.stderr).trim().to_owned())) }
}

/// Folders of the made up plugs, like `card2-Virtual-1`.
fn made_plugs(cards: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(cards).into_iter().flatten().flatten().filter(|e| is_made_up(&e.path())).map(|e| e.path()).collect();
    found.sort();
    found
}

/// Tells the kernel that something was plugged in or pulled out.
fn plug(folder: &Path, is_in: bool) -> Result<()> {
    let status = fs::read_to_string(folder.join("status")).unwrap_or_default();
    if status.trim() == if is_in { "connected" } else { "disconnected" } {
        return Ok(());
    }
    root(&["tee", &folder.join("status").to_string_lossy()], if is_in { "detect\n" } else { "off\n" })?;
    let (card, _) = split(folder);
    root(&["tee", &format!("{CARDS}/{card}/uevent")], "change\n")
}

/// The card, and what the plug is called on it.
fn split(folder: &Path) -> (String, String) {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let (card, plug) = name.split_once('-').unwrap_or((&name, ""));
    (card.to_owned(), plug.to_owned())
}

fn plug_all(is_in: bool) -> Result<()> {
    made_plugs(Path::new(CARDS)).iter().map(|folder| plug(folder, is_in)).fold(Ok(()), Result::and)
}

fn prepare() -> Result<Named> {
    if !is_allowed() {
        return Err(ScreenError::Failed("the virtual monitor is not allowed yet: see Permissions in the agent".into()));
    }
    if !Path::new(MODULE).exists() {
        root(&["modprobe", "vkms"], "")?;
        // It comes plugged in.
        plug_all(false)?;
    }
    for _ in 0..20 {
        if let Some(folder) = made_plugs(Path::new(CARDS)).first() {
            let (card, output) = split(folder);
            return Ok(Named { name: output.clone(), output, card: format!("/dev/dri/{card}") });
        }
        sleep(Duration::from_millis(100));
    }
    Err(ScreenError::Failed("the made up card has no monitor".into()))
}

/// One number is what KDE calls the mode, the other how it is.
fn best_mode(output: &Output, shape: Shape) -> Option<(&str, Shape)> {
    let shapes = output.modes.iter().map(|m| (m.id.as_str(), Shape { width: m.size.width as u32, height: m.size.height as u32, hz: m.refresh.round() as u32 }));
    let best = shape.closest(shapes.clone().map(|(_, s)| s))?;
    shapes.into_iter().find(|(_, s)| *s == best)
}

fn wait_for(name: &str) -> Result<Output> {
    let until = Instant::now() + SHOWS_UP;
    loop {
        if let Some(output) = now()?.into_iter().find(|o| o.name == name && o.enabled) {
            return Ok(output);
        }
        if Instant::now() > until {
            return Err(ScreenError::Failed("the virtual monitor did not show up on the desktop".into()));
        }
        sleep(Duration::from_millis(200));
    }
}

fn set_shape(mut output: Output, shape: Shape) -> Result<Shape> {
    let same = |s: Shape| (s.width, s.height) == (shape.width, shape.height) && s.hz.abs_diff(shape.hz) <= (shape.hz / 100).max(1);
    if !best_mode(&output, shape).is_some_and(|(_, s)| same(s)) {
        // Newer versions can add one. Others take the closest.
        let Shape { width, height, hz } = shape;
        if kde(&[format!("output.{}.addCustomMode.{width}.{height}.{}.reduced", output.id, hz * 1000)]).is_ok() {
            output = wait_for(&output.name)?;
        }
    }
    let Some((id, best)) = best_mode(&output, shape) else { return Ok(shape) };
    kde(&[format!("output.{}.mode.{id}", output.name)])?;
    Ok(best)
}

/// Desktops that cannot be told anything are left as they are.
fn if_possible(done: Result<()>) -> Result<()> {
    if done == Err(ScreenError::Unsupported) { Ok(()) } else { done }
}

fn made_output(all: &[Output]) -> Option<&Output> {
    all.iter().find(|o| o.is_ours())
}

fn switch(names: &str, on: bool) -> Result<()> {
    let all = now()?;
    let word = if on { "enable" } else { "disable" };
    let args: Vec<String> = names.split(',').map(str::trim).filter(|n| all.iter().any(|o| o.name == *n && o.enabled != on)).map(|n| format!("output.{n}.{word}")).collect();
    if args.is_empty() { Ok(()) } else { kde(&args).map(drop) }
}

impl Maker for System {
    /// The kernel has it. Whether it is allowed shows when it is wanted.
    fn can_make(&self) -> bool {
        true
    }

    fn named(&self) -> Result<Named> {
        prepare()
    }

    fn attach(&self, shape: Shape, primary: bool, alone: bool, changes: &mut Changes) -> Result<()> {
        let Named { output, card, .. } = prepare()?;
        *changes = Changes { friendly_name: format!("{}-{output}", card.trim_start_matches("/dev/dri/")), gdi_name: output.clone(), device_path: card, mode: shape, ..Changes::default() };
        plug_all(true)?;
        let shown = match wait_for(&output) {
            Err(ScreenError::Unsupported) => return Ok(()),
            shown => shown?,
        };
        changes.mode = set_shape(shown, shape)?;
        if primary {
            self.set_made_primary(true, changes)?;
        }
        if alone { self.leave_alone(changes) } else { Ok(()) }
    }

    fn set_made_primary(&self, on: bool, changes: &mut Changes) -> Result<()> {
        let all = now()?;
        let ours = made_output(&all);
        let first = |o: &&Output| o.enabled && o.priority == 1 && !o.is_ours();
        if on {
            if changes.layout.is_empty() {
                changes.layout.extend(all.iter().find(first).map(|o| Placed { name: o.name.clone(), ..Placed::default() }));
            }
            return self.make_primary(&ours.ok_or(ScreenError::NotFound)?.name);
        }
        let before = std::mem::take(&mut changes.layout);
        let known = before.first().and_then(|p| all.iter().find(|o| o.name == p.name));
        match known.or_else(|| all.iter().find(first)).or_else(|| all.iter().find(|o| o.enabled && !o.is_ours())) {
            Some(output) => self.make_primary(&output.name),
            None => Ok(()),
        }
    }

    fn leave_alone(&self, changes: &mut Changes) -> Result<()> {
        let all = now()?;
        if !made_output(&all).is_some_and(|o| o.enabled) {
            return Ok(());
        }
        let mut off: Vec<&str> = changes.topology.split_terminator(',').collect();
        let on: Vec<&str> = all.iter().filter(|o| o.enabled && !o.is_ours()).map(|o| o.name.as_str()).collect();
        off.extend(on.iter().filter(|n| !off.contains(n)).copied().collect::<Vec<_>>());
        changes.topology = off.join(",");
        switch(&on.join(","), false)
    }

    fn bring_back(&self, changes: &mut Changes) -> Result<()> {
        match std::mem::take(&mut changes.topology) {
            names if names.is_empty() => Ok(()),
            names => switch(&names, true),
        }
    }

    fn undo(&self, mut changes: Changes) -> Result<()> {
        // Whatever goes wrong, the virtual one has to go.
        let back = if_possible(self.bring_back(&mut changes));
        let primary = if_possible(self.set_made_primary(false, &mut changes));
        let gone = if is_allowed() { plug_all(false) } else { Ok(()) };
        gone.and(back).and(primary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plug_knows_its_card() {
        assert_eq!(split(Path::new("/sys/class/drm/card2-Virtual-1")), ("card2".into(), "Virtual-1".into()));
    }

    #[test]
    fn kdes_modes_have_numbers() {
        let output = &outputs(br#"{"outputs":[{"id":3,"name":"Virtual-1","connected":true,"enabled":true,"modes":[{"id":"1","refreshRate":59.95,"size":{"width":1920,"height":1080}},{"id":"2","refreshRate":60,"size":{"width":2560,"height":1440}}]}]}"#).unwrap()[0];
        let (id, shape) = best_mode(output, "2560x1440@120".parse().unwrap()).unwrap();
        assert_eq!((id, shape.hz), ("2", 60));
        assert_eq!(best_mode(output, "1920x1080@60".parse().unwrap()).unwrap().0, "1");
    }
}
