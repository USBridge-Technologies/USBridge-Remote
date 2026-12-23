//! Puts a downloaded agent in the place of the one that runs. It may do so as
//! the administrator, so it trusts nothing but the signature.

use std::{fs, io, path::{Path, PathBuf}, process::Command};

use sha2::{Digest, Sha256};

use super::{RenewError, Result};
use crate::{cloud::OwnList, download::DownloadError};

pub const ARCHIVE: &str = "agent.archive";
pub const LIST: &str = "manifest.json";
pub const SIGNATURE: &str = "manifest.json.sig";
const TROUBLE: &str = "trouble.txt";

/// What was downloaded, held in memory: a file could be exchanged after the
/// look at it.
fn checked(folder: &Path, key: &str) -> Result<Vec<u8>> {
    let read = |name: &str| fs::read(folder.join(name));
    let wanted = OwnList::read(&read(LIST)?, &read(SIGNATURE)?, key)?;
    let archive = read(ARCHIVE)?;
    if !hex::encode(Sha256::digest(&archive)).eq_ignore_ascii_case(&wanted.file()?.sha256) {
        return Err(DownloadError::Damaged.into());
    }
    Ok(archive)
}

/// Gives back what is to be started then.
pub fn put(folder: &Path, program: &Path, key: &str) -> Result<PathBuf> {
    system::put(checked(folder, key)?, folder, program)
}

/// The part of the work a program with more rights does. It says how it went
/// in a file: nobody sees its output.
pub fn put_from(folder: &Path) -> bool {
    let done = put(folder, &super::Home::real().program, &crate::cloud::Sources::default().release_key);
    if let Err(error) = &done {
        let _ = fs::write(folder.join(TROUBLE), error.to_string());
    }
    done.is_ok()
}

/// Asks the user for the rights.
pub fn put_as_administrator(folder: &Path, program: &Path) -> Result<PathBuf> {
    system::put_as_administrator(folder, program)
}

/// What an earlier update could not remove, as it still ran.
pub fn tidy(program: &Path) {
    system::tidy(program);
}

/// The system's own way to install programs, if the agent came by it.
pub struct PackageManager {
    folder: PathBuf,
    tool: &'static str,
}

pub fn package_manager(program: &Path) -> Option<PackageManager> {
    let folder = program.parent().filter(|_| cfg!(target_os = "linux"))?;
    let tool = ["apt", "pacman", "dnf"].into_iter().find(|t| folder.join(format!("{t}-upgrade")).is_file())?;
    Some(PackageManager { folder: folder.into(), tool })
}

fn run(command: &mut Command) -> io::Result<String> {
    let done = command.output()?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned());
    }
    let why = String::from_utf8_lossy(&done.stderr);
    let last: Vec<_> = why.trim().lines().rev().take(3).collect();
    Err(io::Error::other(last.into_iter().rev().collect::<Vec<_>>().join(" ")))
}

impl PackageManager {
    pub fn upgrade(&self, version: &str, tag: Option<&str>) -> io::Result<()> {
        if tag.is_some() && self.tool == "dnf" {
            return Err(io::Error::other("dnf installs only the newest version: take the AppImage for another one"));
        }
        run(Command::new("pkexec").arg(self.folder.join(format!("{}-upgrade", self.tool))).args(tag))?;
        let installed = match self.tool {
            "dnf" => run(Command::new("rpm").args(["-q", "--qf", "%{VERSION}", "usbridge-agent"]))?,
            "pacman" => run(Command::new("pacman").args(["-Q", "usbridge-agent"]))?,
            _ => run(Command::new("dpkg-query").args(["-W", "-f=${Version}", "usbridge-agent"]))?,
        };
        let order = super::compare(installed.trim_start_matches("usbridge-agent "), version);
        if order.is_lt() || tag.is_some() && order.is_ne() {
            return Err(io::Error::other(format!("{} does not have version {version} yet: try again in a few minutes", self.tool)));
        }
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use usbridge_agent_host::administrator;

    use super::*;

    const NEW: &str = ".new-version";
    const OLD: &str = ".old-version";
    /// The owner's settings of the streamer that comes with the agent.
    const SETTINGS: &str = "rustshine/config";

    /// Files of a folder, by their names in it.
    fn files(folder: &Path, inside: &Path, all: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(folder.join(inside))? {
            let entry = entry?;
            let name = inside.join(entry.file_name());
            if entry.file_type()?.is_dir() { files(folder, &name, all)? } else { all.push(name) }
        }
        Ok(())
    }

    /// A program that runs can be renamed, but neither changed nor deleted.
    fn exchange(new: &Path, old: &Path, home: &Path, names: &[PathBuf]) -> io::Result<()> {
        let mut done = Vec::new();
        let mut one = |name: &PathBuf| {
            let (from, to, aside) = (new.join(name), home.join(name), old.join(name));
            let had = to.exists();
            for folder in [&to, &aside].into_iter().filter_map(|p| p.parent()) {
                fs::create_dir_all(folder)?;
            }
            if had {
                crate::download::rename(&to, &aside)?;
            }
            done.push((to.clone(), had.then_some(aside)));
            crate::download::rename(&from, &to)
        };
        let result = names.iter().try_for_each(&mut one);
        if result.is_err() {
            for (to, aside) in done.into_iter().rev() {
                let _ = fs::remove_file(&to);
                if let Some(aside) = aside {
                    let _ = crate::download::rename(&aside, &to);
                }
            }
        }
        result
    }

    pub fn put(archive: Vec<u8>, _: &Path, program: &Path) -> Result<PathBuf> {
        let home = program.parent().ok_or(RenewError::NotInstalled)?;
        tidy(program);
        // In the folder of the agent, for nobody with fewer rights to
        // exchange anything in between.
        let new = tempfile::Builder::new().prefix(NEW).tempdir_in(home)?;
        crate::download::unzip(io::Cursor::new(archive), new.path(), false)?;
        if !new.path().join(program.file_name().unwrap_or_default()).is_file() {
            return Err(DownloadError::Empty.into());
        }
        let mut names = Vec::new();
        files(new.path(), Path::new(""), &mut names)?;
        names.retain(|name| !(name.starts_with(SETTINGS) && home.join(name).exists()));
        let old = tempfile::Builder::new().prefix(OLD).tempdir_in(home)?;
        exchange(new.path(), old.path(), home, &names)?;
        // What still runs is removed by the next one.
        drop(old);
        Ok(program.to_owned())
    }

    pub fn put_as_administrator(folder: &Path, program: &Path) -> Result<PathBuf> {
        administrator::run(&std::env::current_exe()?, &["--put-update", &folder.to_string_lossy()])?;
        match fs::read_to_string(folder.join(TROUBLE)) {
            Ok(why) => Err(io::Error::other(why).into()),
            Err(_) => Ok(program.to_owned()),
        }
    }

    pub fn tidy(program: &Path) {
        for entry in program.parent().and_then(|home| fs::read_dir(home).ok()).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(OLD) || name.starts_with(NEW) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn all_or_nothing_is_exchanged() {
            let home = tempfile::tempdir().unwrap();
            let at = |name: &str| home.path().join(name);
            for (name, text) in [("a.exe", "old"), ("lib/b.dll", "old"), ("new/a.exe", "new"), ("new/lib/b.dll", "new"), ("new/lib/c.dll", "new")] {
                fs::create_dir_all(at(name).parent().unwrap()).unwrap();
                fs::write(at(name), text).unwrap();
            }
            let read = |name: &str| fs::read_to_string(at(name)).unwrap_or_default();
            let names = ["a.exe", "lib/b.dll", "missing"].map(PathBuf::from);
            assert!(exchange(&at("new"), &at("old1"), home.path(), &names).is_err());
            assert_eq!((read("a.exe"), read("lib/b.dll")), ("old".into(), "old".into()));
            fs::write(at("new/a.exe"), "new").unwrap();
            fs::write(at("new/lib/b.dll"), "new").unwrap();
            let names = ["a.exe", "lib/b.dll", "lib/c.dll"].map(PathBuf::from);
            exchange(&at("new"), &at("old2"), home.path(), &names).unwrap();
            assert_eq!((read("a.exe"), read("lib/c.dll"), read("old2/a.exe")), ("new".into(), "new".into(), "old".into()));
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::io::Write;

    use super::*;

    /// It is a single file, which may run while another takes its place.
    pub fn put(archive: Vec<u8>, _: &Path, program: &Path) -> Result<PathBuf> {
        let home = program.parent().ok_or(RenewError::NotInstalled)?;
        if !archive.starts_with(b"\x7fELF") {
            return Err(DownloadError::Empty.into());
        }
        let mut new = tempfile::Builder::new().prefix(".usbridge-update-").tempfile_in(home)?;
        new.write_all(&archive)?;
        new.as_file().set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
        new.as_file().sync_all()?;
        new.persist(program).map_err(|e| e.error)?;
        Ok(program.to_owned())
    }

    pub fn put_as_administrator(_: &Path, program: &Path) -> Result<PathBuf> {
        let folder = program.parent().unwrap_or(program).display();
        Err(io::Error::new(io::ErrorKind::PermissionDenied, format!("this user may not change {folder}")).into())
    }

    pub fn tidy(_: &Path) {}
}

#[cfg(target_os = "macos")]
mod system {
    use std::io::Write;

    use super::*;

    const APP: &str = "USBridgeAgent.app";
    /// `$1` is the new app and `$2` the place for it.
    const SWAP: &str = r#"set -e
new="$(dirname "$2")/.usbridge-update-staged.app"
old="$(dirname "$2")/.usbridge-update-previous.app"
rm -rf "$new" "$old"
ditto "$1" "$new"
if [ -e "$2" ]; then mv "$2" "$old"; fi
mv "$new" "$2" || { [ ! -e "$old" ] || mv "$old" "$2"; exit 1; }
rm -rf "$old""#;
    const ASK: &str = "on run {what, app, target}\ndo shell script \"/bin/sh -c \" & quoted form of what & \" sh \" & quoted form of app & \" \" & quoted form of target with administrator privileges with prompt \"USBridge Agent wants to install its new version.\"\nend run";

    /// macOS runs an app it does not trust yet from a hidden copy, which
    /// cannot be replaced.
    fn place(program: &Path) -> Result<PathBuf> {
        let app = program.ancestors().find(|p| p.file_name().is_some_and(|n| n == APP)).ok_or(RenewError::NotInstalled)?;
        let hidden = app.components().any(|c| c.as_os_str() == "AppTranslocation");
        Ok(if hidden { Path::new("/Applications").join(APP) } else { app.to_owned() })
    }

    pub fn put(archive: Vec<u8>, folder: &Path, program: &Path) -> Result<PathBuf> {
        let place = place(program)?;
        let mut image = tempfile::Builder::new().suffix(".dmg").tempfile_in(folder)?;
        image.write_all(&archive)?;
        let new = folder.join(APP);
        crate::download::copy_app(image.path(), &new)?;
        run(Command::new("codesign").args(["--verify", "--deep", "--strict"]).arg(&new))?;
        run(Command::new("spctl").args(["--assess", "--type", "execute"]).arg(&new))?;
        run(Command::new("/bin/sh").args(["-c", SWAP, "sh"]).arg(&new).arg(&place)).map_err(|error| {
            let denied = ["Permission denied", "not permitted", "Read-only"].iter().any(|w| error.to_string().contains(w));
            if denied { io::Error::new(io::ErrorKind::PermissionDenied, error) } else { error }
        })?;
        Ok(place)
    }

    /// The new app lies there checked.
    pub fn put_as_administrator(folder: &Path, program: &Path) -> Result<PathBuf> {
        let place = place(program)?;
        run(Command::new("osascript").args(["-e", ASK, SWAP]).arg(folder.join(APP)).arg(&place))?;
        Ok(place)
    }

    pub fn tidy(_: &Path) {}
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
    use base64::{Engine, engine::general_purpose::STANDARD as B64};
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_signed_agent_is_taken() {
        let folder = tempfile::tempdir().unwrap();
        let key = Ed25519KeyPair::generate().unwrap();
        let public = B64.encode(key.public_key());
        let write = |name: &str, content: &[u8]| fs::write(folder.path().join(name), content).unwrap();
        let list = |app: &str| json!({ "app": app, "version": "4.1.0", "platforms": { OwnList::platform(): { "asset": "a.zip", "sha256": hex::encode(Sha256::digest(b"agent")) } } }).to_string();
        let sign = |text: &str| {
            write(LIST, text.as_bytes());
            write(SIGNATURE, B64.encode(key.sign(text.as_bytes())).as_bytes());
        };
        write(ARCHIVE, b"agent");
        sign(&list("agent"));
        assert_eq!(checked(folder.path(), &public).unwrap(), b"agent");
        let other = B64.encode(Ed25519KeyPair::generate().unwrap().public_key());
        assert!(checked(folder.path(), &other).is_err());
        write(ARCHIVE, b"another");
        assert!(matches!(checked(folder.path(), &public), Err(RenewError::Download(DownloadError::Damaged))));
        write(ARCHIVE, b"agent");
        // The same key signs other things.
        sign(&list("client"));
        assert!(checked(folder.path(), &public).is_err());
    }
}
