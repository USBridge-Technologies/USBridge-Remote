//! Linux: a small program of the administrator's that starts a streamer with
//! the right to read the screen straight from the graphics card, and to go
//! before other work. It starts only what USBridge signed, or what lies in a
//! folder nobody but the administrator can write to.

use std::{io, path::PathBuf};

/// What it is to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Streamer {
    /// From its signed release.
    Usbridge { release: PathBuf },
    /// A copy that belongs to the administrator, made of the signed release.
    Tree { name: &'static str, program: PathBuf, release: PathBuf },
}

/// The launcher, and what to tell it before the streamer's own arguments.
pub type Start = (PathBuf, Vec<String>);

#[cfg(target_os = "linux")]
mod system {
    use std::{ffi::CString, fs, os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}}, path::Path, process::Command, sync::{Mutex, PoisonError}, time::SystemTime};

    use sha2::{Digest, Sha256};

    use super::*;
    use crate::polkit::as_root;

    const NAME: &str = "usbridge-streamer-launch";
    const HOME: &str = "/usr/local/libexec/usbridge";
    /// It understands everything used here since then.
    const PROTOCOL: u32 = 6;
    const RULE_FILE: &str = "/etc/polkit-1/rules.d/49-usbridge-streamer.rules";
    /// An update of a streamer needs no password: the launcher checks who
    /// signed it.
    const RULE: &str = r#"polkit.addRule(function(action, subject) {
    if (action.id != "org.freedesktop.policykit.exec") return;
    if (action.lookup("program") != "/usr/local/libexec/usbridge/usbridge-streamer-launch") return;
    var cmd = action.lookup("command_line") || "";
    if (/^\/usr\/local\/libexec\/usbridge\/usbridge-streamer-launch (--install-tree (sunshine|vibepollo) \/\S+|--grant-priority(\s+\S+)*)$/.test(cmd)) return polkit.Result.YES;
});
"#;
    /// `$1` is a copy of the launcher, `$2` its SHA-256, `$3` the user, `$4`
    /// the file for the rule, which comes in.
    const INSTALL: &str = r#"set -e
umask 022
home=/usr/local/libexec/usbridge
new="$home/.usbridge-streamer-launch.tmp"
install -d -o root -g root -m 0755 "$home" "$home/empty"
install -o root -g root -m 0755 "$1" "$new"
echo "$2  $new" | sha256sum -c --status
setcap cap_sys_admin,cap_sys_nice=ep "$new"
mv -f "$new" "$home/usbridge-streamer-launch"
users="$home/allowed-uids"
touch "$users"
chown root:root "$users"
chmod 0644 "$users"
grep -qx "$3" "$users" || echo "$3" >>"$users"
for name in sunshine vibepollo; do
    program="$home/$name/usr/bin/$name"
    if [ -f "$program" ]; then setcap -r "$program" 2>/dev/null || true; fi
done
rm -f /etc/ld.so.conf.d/usbridge-streamer.conf
ldconfig || true
install -d -m 0755 "$(dirname "$4")"
cat >"$4.tmp"
chmod 0644 "$4.tmp"
mv -f "$4.tmp" "$4""#;

    const SYS_ADMIN: u32 = 21;
    const SYS_NICE: u32 = 23;

    fn path() -> PathBuf {
        Path::new(HOME).join(NAME)
    }

    fn uid() -> u32 {
        // SAFETY: cannot fail.
        unsafe { libc::getuid() }
    }

    fn is_roots(path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|m| m.uid() == 0 && !m.is_symlink() && m.mode() & 0o022 == 0)
    }

    /// The rights a program has whoever starts it, as a set of bits.
    fn rights(path: &Path) -> u32 {
        let Ok(path) = CString::new(path.as_os_str().as_bytes()) else { return 0 };
        let mut value = [0u8; 24];
        // SAFETY: both texts end with zero, and the room is as large as told.
        let length = unsafe { libc::lgetxattr(path.as_ptr(), c"security.capability".as_ptr(), value.as_mut_ptr().cast(), value.len()) };
        if length >= 8 { u32::from_le_bytes([value[4], value[5], value[6], value[7]]) } else { 0 }
    }

    fn protocol() -> u32 {
        let said = Command::new(path()).arg("--version").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        said.trim().split_once("protocol=").and_then(|(_, n)| n.parse().ok()).unwrap_or(0)
    }

    fn has(right: u32) -> bool {
        let users = Path::new(HOME).join("allowed-uids");
        let me = uid().to_string();
        is_roots(Path::new(HOME)) && is_roots(&path()) && rights(&path()) & (1 << right) != 0
            && is_roots(&users) && fs::read_to_string(users).is_ok_and(|users| users.lines().any(|u| u.trim() == me))
            && protocol() >= PROTOCOL
    }

    /// The one that came with the agent.
    fn brought() -> io::Result<PathBuf> {
        let beside = std::env::current_exe()?.with_file_name(NAME);
        let image = std::env::var_os("APPDIR").map(|top| Path::new(&top).join("usr/bin").join(NAME));
        [Some(beside), image].into_iter().flatten().find(|p| p.is_file()).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "this copy of the agent came without the program that starts streamers with more rights"))
    }

    fn has_rule() -> bool {
        fs::read_to_string(RULE_FILE).is_ok_and(|rule| rule == RULE)
    }

    fn is_current() -> bool {
        let same = || Some(fs::read(brought().ok()?).ok()? == fs::read(path()).ok()?);
        has(SYS_ADMIN) && has_rule() && same().unwrap_or(true)
    }

    fn install() -> io::Result<()> {
        if is_current() {
            return Ok(());
        }
        let program = fs::read(brought()?)?;
        // The administrator may not see the folder of an AppImage.
        let copy = std::env::temp_dir().join(format!("{NAME}-{}", std::process::id()));
        let _ = fs::remove_file(&copy);
        let mut options = fs::OpenOptions::new();
        let done = options.write(true).create_new(true).mode(0o755).open(&copy).and_then(|mut file| io::Write::write_all(&mut file, &program)).and_then(|()| {
            let sum: String = Sha256::digest(&program).iter().map(|b| format!("{b:02x}")).collect();
            as_root(INSTALL, &[&copy.to_string_lossy(), &sum, &uid().to_string(), RULE_FILE], RULE)
        });
        let _ = fs::remove_file(&copy);
        done?;
        if has(SYS_ADMIN) { Ok(()) } else { Err(io::Error::other("the system does not let the launcher have its rights")) }
    }

    /// Asks the launcher for something its rule allows.
    fn tell(args: &[&str]) -> io::Result<()> {
        let done = Command::new("pkexec").arg(path()).args(args).output()?;
        if done.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())) }
    }

    /// Reading a hundred megabytes every few seconds would be too much.
    fn sum(program: &Path) -> Option<String> {
        static KNOWN: Mutex<Option<(PathBuf, SystemTime, String)>> = Mutex::new(None);
        let changed = fs::metadata(program).ok()?.modified().ok()?;
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, _, sum)) = known.as_ref().filter(|(path, when, _)| path == program && *when == changed) {
            return Some(sum.clone());
        }
        let sum: String = Sha256::digest(fs::read(program).ok()?).iter().map(|b| format!("{b:02x}")).collect();
        *known = Some((program.to_owned(), changed, sum.clone()));
        Some(sum)
    }

    fn has_tree(name: &str) -> bool {
        let top = Path::new(HOME).join(name);
        is_roots(&top) && is_roots(&top.join("usr/bin").join(name))
    }

    pub fn start(streamer: &Streamer) -> Option<Start> {
        if !has(SYS_ADMIN) {
            return None;
        }
        let args = match streamer {
            Streamer::Usbridge { release } => {
                let said = Command::new(path()).arg("--verify").arg(release).output().ok()?;
                if !said.status.success() || !String::from_utf8_lossy(&said.stdout).lines().any(|l| l == "cap=1") {
                    tracing::warn!(target: "streamer", why = %String::from_utf8_lossy(&said.stderr).trim(), "it starts without the right to read the graphics card");
                    return None;
                }
                vec!["--run".into(), release.to_string_lossy().into_owned(), "--".into()]
            }
            // An older copy is better than none: see `is_ready`.
            Streamer::Tree { name, .. } => has_tree(name).then(|| vec![format!("--run-{name}"), "--".into()])?,
        };
        Some((path(), args))
    }

    pub fn is_ready(streamer: &Streamer) -> bool {
        match streamer {
            Streamer::Usbridge { .. } => start(streamer).is_some(),
            Streamer::Tree { name, program, .. } => {
                let made_of = fs::read_to_string(Path::new(HOME).join(format!("{name}.sha256"))).unwrap_or_default();
                has(SYS_ADMIN) && has_tree(name) && sum(program).is_some_and(|sum| sum == made_of.trim())
            }
        }
    }

    pub fn refresh(streamer: &Streamer) -> io::Result<()> {
        let Streamer::Tree { name, release, .. } = streamer else { return Ok(()) };
        if is_ready(streamer) || !has(SYS_ADMIN) || !has_rule() {
            return Ok(());
        }
        copy(name, release)
    }

    fn copy(name: &str, release: &Path) -> io::Result<()> {
        if !release.join("manifest.json.sig").is_file() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "only a streamer the agent downloaded can read the graphics card"));
        }
        let release = release.to_string_lossy();
        if release.contains(char::is_whitespace) {
            return Err(io::Error::other("the agent's folder has a space in its name, which the system does not allow here"));
        }
        tell(&["--install-tree", name, &release])
    }

    pub fn allow(streamer: &Streamer) -> io::Result<()> {
        install()?;
        match streamer {
            Streamer::Tree { name, release, .. } if !is_ready(streamer) => copy(name, release)?,
            _ => {}
        }
        if is_ready(streamer) { Ok(()) } else { Err(io::Error::other("the launcher does not accept this streamer")) }
    }

    pub fn has_priority() -> bool {
        has(SYS_NICE)
    }

    pub fn give_priority(others: &[PathBuf]) -> io::Result<()> {
        install()?;
        let others: Vec<_> = others.iter().map(|p| p.to_string_lossy()).collect();
        let mut args = vec!["--grant-priority"];
        args.extend(others.iter().map(AsRef::as_ref));
        tell(&args)?;
        if has_priority() { Ok(()) } else { Err(io::Error::other("the system does not let the launcher have its rights")) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn nothing_runs_that_anybody_could_change() {
            let folder = std::env::temp_dir();
            assert!(!is_roots(&folder), "everybody may write there");
            assert!(is_roots(Path::new("/etc/passwd")));
            assert_eq!(rights(Path::new("/etc/passwd")), 0);
            let nothing = Streamer::Tree { name: "none", program: folder.join("none"), release: folder };
            assert!(start(&nothing).is_none() && !is_ready(&nothing));
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use super::*;

    pub fn start(_: &Streamer) -> Option<Start> {
        None
    }

    pub fn is_ready(_: &Streamer) -> bool {
        false
    }

    pub fn refresh(_: &Streamer) -> io::Result<()> {
        Ok(())
    }

    pub fn allow(_: &Streamer) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn has_priority() -> bool {
        false
    }

    pub fn give_priority(_: &[PathBuf]) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// How to start it, if it may.
pub fn start(streamer: &Streamer) -> Option<Start> {
    system::start(streamer)
}

/// It may, and it is this very version.
pub fn is_ready(streamer: &Streamer) -> bool {
    system::is_ready(streamer)
}

/// Copies a new version, if that needs no password. It takes a while.
pub fn refresh(streamer: &Streamer) -> io::Result<()> {
    system::refresh(streamer)
}

/// Asks for the administrator's password.
pub fn allow(streamer: &Streamer) -> io::Result<()> {
    system::allow(streamer)
}

/// Streaming goes before other work.
pub fn has_priority() -> bool {
    system::has_priority()
}

/// Also for programs it does not start itself.
pub fn give_priority(others: &[PathBuf]) -> io::Result<()> {
    system::give_priority(others)
}
