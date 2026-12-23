//! KWin may give a part of the screen its own layer in the graphics card. A
//! streamer that reads the card then sees the parts change places while
//! windows move, and the picture flickers. Told not to, KWin makes one
//! picture of everything, as other desktops do.

use std::{env, fs, io, path::{Path, PathBuf}, process::Command};

const FILE: &str = "plasma-workspace/env/usbridge-kwin-single-plane.sh";
/// Plasma reads it when the user logs in.
const SCRIPT: &str = "\
# USBridge: KWin makes one picture of the whole screen, without layers of the
# graphics card that change while windows move. Delete this file and log in
# again to undo it.
export KWIN_DRM_NO_DIRECT_SCANOUT=1
export KWIN_USE_OVERLAYS=0
";

fn says_so<'a>(lines: impl Iterator<Item = &'a str> + Clone) -> bool {
    ["KWIN_DRM_NO_DIRECT_SCANOUT=1", "KWIN_USE_OVERLAYS=0"].into_iter().all(|wanted| lines.clone().any(|l| l.trim().trim_start_matches("export ") == wanted))
}

/// What the running KWin was started with.
fn surroundings() -> Option<String> {
    let processes = fs::read_dir("/proc").ok()?.flatten().map(|p| p.path());
    let kwin = processes.into_iter().find(|p| fs::read_to_string(p.join("comm")).is_ok_and(|name| name.trim() == "kwin_wayland"))?;
    Some(fs::read(kwin.join("environ")).map(|e| String::from_utf8_lossy(&e).into_owned()).unwrap_or_default())
}

fn settings() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map_or_else(|| env::home_dir().unwrap_or_default().join(".config"), PathBuf::from)
}

fn is_written(settings: &Path) -> bool {
    fs::read_to_string(settings.join(FILE)).is_ok_and(|text| says_so(text.lines()))
}

fn write(settings: &Path) -> io::Result<()> {
    let path = settings.join(FILE);
    fs::create_dir_all(path.parent().expect("a folder of Plasma"))?;
    fs::write(path, SCRIPT)
}

/// `None` where the desktop is not KWin's.
pub fn is_single_plane() -> Option<bool> {
    surroundings().map(|now| says_so(now.split('\0')) || is_written(&settings()))
}

/// Counts from the next login.
pub fn make_single_plane() -> io::Result<()> {
    write(&settings())
}

/// KWin shows its screens to a program only if a file like this names it.
fn entry(program: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Punktfunk Host\nComment=Lets KWin show the screen to this program (made by USBridge Agent)\nExec={}\nTerminal=false\nNoDisplay=true\nX-KDE-Wayland-Interfaces=zkde_screencast_unstable_v1,org_kde_kwin_fake_input,org_kde_plasma_window_management\n",
        program.display()
    )
}

/// Tells if there is anything new for KWin to read.
fn introduce_in(folder: &Path, program: &Path) -> io::Result<bool> {
    // KWin knows a program by its real place.
    let text = entry(&fs::canonicalize(program)?);
    // The name Punktfunk's own packages give it.
    let path = folder.join("io.unom.Punktfunk.Host.desktop");
    if fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    fs::create_dir_all(folder)?;
    fs::write(path, text).map(|()| true)
}

/// Lets Punktfunk watch the screen. The file stays: KWin remembers its first
/// answer to a program until the next login.
pub fn introduce(program: &Path) -> io::Result<()> {
    let data = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map_or_else(|| env::home_dir().unwrap_or_default().join(".local/share"), PathBuf::from);
    if introduce_in(&data.join("applications"), program)? {
        // KDE reads such files through a list of its own.
        let _ = ["kbuildsycoca6", "kbuildsycoca5"].into_iter().find_map(|tool| Command::new(tool).output().ok());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_introduced_once() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("punktfunk-host");
        fs::write(&program, "").unwrap();
        let entries = folder.path().join("applications");
        assert!(introduce_in(&entries, &program).unwrap());
        assert!(!introduce_in(&entries, &program).unwrap());
        assert!(introduce_in(&entries, &folder.path().join("missing")).is_err());
    }

    #[test]
    fn the_file_says_what_is_looked_for() {
        let folder = tempfile::tempdir().unwrap();
        assert!(!is_written(folder.path()));
        write(folder.path()).unwrap();
        assert!(is_written(folder.path()));
        assert!(says_so("A=1\0KWIN_USE_OVERLAYS=0\0KWIN_DRM_NO_DIRECT_SCANOUT=1\0".split('\0')));
        assert!(!says_so("KWIN_USE_OVERLAYS=0".lines()));
    }
}
