//! Gets a streamer from the internet and puts it in the place of the old one.

use std::{fs::{self, File}, io::{self, BufReader, Read, Write}, path::{Component, Path, PathBuf}, time::Duration};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use crate::{cloud::{Cloud, CloudError, Release}, streamer::kind::{Kind, Places}};

/// More than any streamer needs.
const LARGEST: u64 = 2 << 30;

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error("the download is damaged or was tampered with")]
    Damaged,
    #[error("the archive cannot be unpacked: {0}")]
    Archive(String),
    #[error("the archive is without the program")]
    Empty,
    #[error("{0}")]
    File(#[from] io::Error),
}

type Result<T, E = DownloadError> = std::result::Result<T, E>;

/// A folder beside `folder`.
fn beside(folder: &Path, what: &str) -> PathBuf {
    let mut name = folder.file_name().unwrap_or_default().to_owned();
    name.push(what);
    folder.with_file_name(name)
}

fn delete(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(about) if about.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(_) => Ok(()),
    }
}

/// A virus scanner may still look at what was just written.
pub(crate) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 20;
    loop {
        match fs::rename(from, to) {
            Err(_) if tries > 0 => {
                tries -= 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            done => return done,
        }
    }
}

/// Unpacked beside the old one, which it can replace at once.
pub struct Ready {
    kind: Kind,
    live: PathBuf,
    next: PathBuf,
    /// The signed archive, which the program that gives a streamer its rights
    /// on Linux checks by itself.
    kept: Option<PathBuf>,
}

impl Drop for Ready {
    fn drop(&mut self) {
        for left in [Some(&self.next), self.kept.as_ref()].into_iter().flatten() {
            let _ = delete(left);
        }
    }
}

/// These have their settings in the same folder, or did once: only files the
/// archive has are replaced.
fn is_flat(kind: Kind) -> bool {
    matches!(kind, Kind::Usbridge | Kind::Punktfunk)
}

/// `progress` hears how much is done, from 0 to 1, or less than 0 if nobody
/// knows.
pub async fn prepare(cloud: &Cloud, release: Release, places: &Places, progress: impl Fn(f64)) -> Result<Ready> {
    fs::create_dir_all(&places.state)?;
    let archive = fetch(cloud, &release, &places.state, progress).await?;
    let places = places.clone();
    tokio::task::spawn_blocking(move || unpack(&release, &archive, &places)).await.map_err(|_| DownloadError::Empty)?
}

pub(crate) async fn fetch(cloud: &Cloud, release: &Release, folder: &Path, progress: impl Fn(f64)) -> Result<NamedTempFile> {
    let mut answer = cloud.http.get(&release.url).send().await.and_then(reqwest::Response::error_for_status).map_err(CloudError::from)?;
    let size = answer.content_length().filter(|s| *s > 0);
    let mut file = tempfile::Builder::new().prefix(".download-").tempfile_in(folder)?;
    let (mut hash, mut done) = (Sha256::new(), 0u64);
    while let Some(part) = answer.chunk().await.map_err(CloudError::from)? {
        done += part.len() as u64;
        if done > LARGEST {
            return Err(DownloadError::Damaged);
        }
        hash.update(&part);
        file.write_all(&part)?;
        progress(size.map_or(-1.0, |size| (done as f64 / size as f64).min(1.0)));
    }
    if !hex::encode(hash.finalize()).eq_ignore_ascii_case(&release.sha256) {
        return Err(DownloadError::Damaged);
    }
    file.flush()?;
    Ok(file)
}

/// A single program out of an archive, which waits beside its place.
pub struct Program {
    new: tempfile::TempDir,
    name: String,
    home: PathBuf,
}

impl Program {
    /// It must not run. If it goes wrong, the old one stays.
    pub fn install(self) -> io::Result<()> {
        swap(&self.new.path().join(&self.name), &self.home.join(&self.name))
    }
}

pub async fn one_program(cloud: &Cloud, release: Release, name: &str, home: &Path) -> Result<Program> {
    fs::create_dir_all(home)?;
    let archive = fetch(cloud, &release, home, |_| {}).await?;
    let ready = Program { new: tempfile::Builder::new().prefix(".new-").tempdir_in(home)?, name: name.into(), home: home.into() };
    tokio::task::spawn_blocking(move || {
        let from = BufReader::new(File::open(&archive)?);
        if release.file.ends_with(".zip") { unzip(from, ready.new.path(), true)? } else { untar(from, ready.new.path(), true)? }
        if ready.new.path().join(&ready.name).is_file() { Ok(ready) } else { Err(DownloadError::Empty) }
    })
    .await
    .map_err(|_| DownloadError::Empty)?
}

fn unpack(release: &Release, archive: &NamedTempFile, places: &Places) -> Result<Ready> {
    let kind = release.kind;
    let live = places.downloaded(kind);
    let mut ready = Ready { kind, next: beside(&live, ".next"), live, kept: None };
    delete(&ready.next)?;
    fs::create_dir_all(&ready.next)?;
    let (from, to, flat) = (BufReader::new(File::open(archive)?), ready.next.as_path(), is_flat(kind));
    if release.file.ends_with(".zip") {
        unzip(from, to, flat)?;
    } else if release.file.ends_with(".dmg") {
        copy_app(archive.path(), &to.join("Sunshine.app"))?;
    } else {
        untar(from, to, flat)?;
    }
    let program = places.downloaded_program(kind);
    if !program.strip_prefix(&ready.live).is_ok_and(|p| ready.next.join(p).is_file()) {
        return Err(DownloadError::Empty);
    }
    fs::write(ready.next.join("VERSION"), format!("{}\n", release.version))?;
    if cfg!(target_os = "linux") && [Kind::Usbridge, Kind::Sunshine, Kind::Vibepollo].contains(&kind) {
        let kept = if kind == Kind::Usbridge { ready.next.join("release") } else { beside(&ready.live, ".release.next") };
        delete(&kept)?;
        if let Some(signed) = &release.signed {
            fs::create_dir_all(&kept)?;
            fs::write(kept.join("manifest.json"), &signed.text)?;
            fs::write(kept.join("manifest.json.sig"), &signed.signature)?;
            fs::copy(archive.path(), kept.join(&release.file))?;
        }
        ready.kept = (kind != Kind::Usbridge).then_some(kept);
    }
    Ok(ready)
}

impl Ready {
    /// The streamer must not run. If it goes wrong, the old one stays.
    pub fn install(self) -> io::Result<()> {
        if is_flat(self.kind) {
            fs::create_dir_all(&self.live)?;
            let mut names: Vec<_> = fs::read_dir(&self.next)?.filter_map(|e| Some(e.ok()?.file_name())).collect();
            // The version says that all the others are there.
            names.sort_by_key(|name| name == "VERSION");
            for name in names {
                swap(&self.next.join(&name), &self.live.join(&name))?;
            }
        } else {
            let (settings, new) = (self.live.join("config"), self.next.join("config"));
            if settings.is_dir() && !new.exists() {
                copy_folder(&settings, &new)?;
            }
            swap(&self.next, &self.live)?;
        }
        if let Some(kept) = self.kept.as_ref().filter(|k| k.is_dir()) {
            swap(kept, &beside(&self.live, ".release"))?;
        }
        Ok(())
    }
}

fn swap(new: &Path, live: &Path) -> io::Result<()> {
    let old = beside(live, ".old");
    delete(&old)?;
    let had = live.exists();
    if had {
        rename(live, &old)?;
    }
    if let Err(error) = rename(new, live) {
        if had {
            rename(&old, live)?;
        }
        return Err(error);
    }
    let _ = delete(&old);
    Ok(())
}

/// Brings back what an update was replacing when the power went.
pub fn recover(places: &Places) {
    for kind in Kind::ALL.into_iter().filter(|k| !is_flat(*k)) {
        let live = places.downloaded(kind);
        let old = beside(&live, ".old");
        if !live.exists() && old.is_dir() {
            tracing::warn!(target: "streamer", kind = kind.id(), "an update was cut short; the old version is back");
            let _ = fs::rename(old, live);
        }
    }
}

fn copy_folder(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if entry.file_type()?.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Where a file of an archive goes, if that is inside the folder.
fn inside(name: &str, flat: bool) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let mut path = PathBuf::new();
    for part in Path::new(&name).components() {
        match part {
            Component::Normal(part) if !part.to_string_lossy().contains(':') => path.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    let path = if flat { path.file_name()?.into() } else { path };
    (!path.as_os_str().is_empty()).then_some(path)
}

fn write(path: &Path, content: &mut impl Read, left: &mut u64, executable: bool) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = File::create(path)?;
    let size = io::copy(&mut content.take(*left), &mut file)?;
    *left -= size;
    if *left == 0 {
        return Err(DownloadError::Archive("it is too large".into()));
    }
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(if executable { 0o755 } else { 0o644 }))?;
    #[cfg(windows)]
    let _ = executable;
    Ok(())
}

pub(crate) fn unzip(archive: impl Read + io::Seek, to: &Path, flat: bool) -> Result<()> {
    let bad = |error: zip::result::ZipError| DownloadError::Archive(error.to_string());
    let mut zip = zip::ZipArchive::new(archive).map_err(bad)?;
    // All may be in one folder more, which is of no use here.
    let first = |name: &str| name.replace('\\', "/").split_once('/').map(|(top, _)| top.to_owned());
    let tops: std::collections::BTreeSet<_> = zip.file_names().filter_map(Result::ok).map(|name| first(&name)).collect();
    let extra = match tops.first() {
        Some(Some(top)) if tops.len() == 1 => Some(top.clone()),
        _ => tops.contains(&Some("Sunshine".into())).then(|| "Sunshine".into()),
    };
    let mut left = LARGEST;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(bad)?;
        let name = entry.name().map_err(bad)?.replace('\\', "/");
        let name = match (&extra, name.split_once('/')) {
            (Some(extra), Some((top, rest))) if top == extra => rest,
            (Some(_), _) => continue,
            (None, _) => &name,
        };
        if entry.is_dir() {
            continue;
        }
        if let Some(path) = inside(name, flat) {
            write(&to.join(path), &mut entry, &mut left, true)?;
        }
    }
    Ok(())
}

fn untar(archive: impl Read, to: &Path, flat: bool) -> Result<()> {
    let bad = |error: io::Error| DownloadError::Archive(error.to_string());
    let mut tar = tar::Archive::new(GzDecoder::new(archive));
    let mut left = LARGEST;
    for entry in tar.entries().map_err(bad)? {
        let mut entry = entry.map_err(bad)?;
        let name = entry.path().map_err(bad)?.to_string_lossy().into_owned();
        let Some(path) = inside(&name, flat) else { continue };
        match entry.header().entry_type() {
            tar::EntryType::Regular => {
                let executable = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
                write(&to.join(path), &mut entry, &mut left, executable)?;
            }
            tar::EntryType::Symlink if !flat => {
                let Some(target) = entry.link_name().map_err(bad)? else { continue };
                if stays_inside(&path, &target) {
                    link(&target, &to.join(path))?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// A link at `path` to `target` leads nowhere outside.
fn stays_inside(path: &Path, target: &Path) -> bool {
    let mut depth = path.components().count() as i64 - 1;
    target.components().all(|part| {
        match part {
            Component::Normal(_) => depth += 1,
            Component::ParentDir => depth -= 1,
            Component::CurDir => {}
            _ => return false,
        }
        depth >= 0
    })
}

#[cfg(unix)]
fn link(target: &Path, path: &Path) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    delete(path)?;
    std::os::unix::fs::symlink(target, path)
}

/// Archives for Windows have none.
#[cfg(windows)]
fn link(_: &Path, _: &Path) -> io::Result<()> {
    Ok(())
}

/// Copies the application out of a disk image.
#[cfg(target_os = "macos")]
pub(crate) fn copy_app(image: &Path, to: &Path) -> Result<()> {
    use std::process::Command;
    fn run(command: &mut Command) -> Result<()> {
        let output = command.output()?;
        if output.status.success() { Ok(()) } else { Err(DownloadError::Archive(String::from_utf8_lossy(&output.stderr).trim().to_owned())) }
    }
    let mount = tempfile::tempdir()?;
    run(Command::new("hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(mount.path()).arg(image))?;
    let app = fs::read_dir(mount.path())?.filter_map(|e| Some(e.ok()?.path())).find(|p| p.extension().is_some_and(|e| e == "app"));
    let copied = app.ok_or(DownloadError::Empty).and_then(|app| run(Command::new("ditto").arg(app).arg(to)));
    if run(Command::new("hdiutil").arg("detach").arg(mount.path()).arg("-quiet")).is_err() {
        run(Command::new("hdiutil").arg("detach").arg(mount.path()).args(["-force", "-quiet"]))?;
    }
    copied
}

#[cfg(not(target_os = "macos"))]
fn copy_app(_: &Path, _: &Path) -> Result<()> {
    Err(DownloadError::Archive("a disk image is for macOS only".into()))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn zip(files: &[(&str, &str)]) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap()
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        found.sort();
        found
    }

    #[test]
    fn nothing_leaves_the_folder() {
        for bad in ["../x", "a/../../x", "/etc/passwd", r"..\x", r"c:\x", "a/c:/x", "", "."] {
            assert_eq!(inside(bad, false), None, "{bad}");
        }
        assert_eq!(inside("./a/b", false), Some(Path::new("a").join("b")));
        assert_eq!(inside(r"a\b", true), Some("b".into()));
        assert!(stays_inside(Path::new("usr/lib/x.so"), Path::new("../lib/x.so.1")));
        assert!(!stays_inside(Path::new("usr/x"), Path::new("../../x")));
        assert!(!stays_inside(Path::new("usr/x"), Path::new("/bin/sh")));
    }

    #[test]
    fn an_extra_folder_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        unzip(zip(&[("Rubylight-1.0/a.exe", "a"), ("Rubylight-1.0/assets/b", "b"), ("Rubylight-1.0/../../c", "c")]), folder.path(), false).unwrap();
        assert_eq!(files(folder.path()), ["a.exe", "assets"]);
        let folder = tempfile::tempdir().unwrap();
        unzip(zip(&[("Sunshine/sunshine.exe", "a"), ("readme.txt", "b")]), folder.path(), false).unwrap();
        assert_eq!(files(folder.path()), ["sunshine.exe"]);
        let folder = tempfile::tempdir().unwrap();
        unzip(zip(&[("bin/a.exe", "a"), ("b.dll", "b")]), folder.path(), true).unwrap();
        assert_eq!(files(folder.path()), ["a.exe", "b.dll"]);
    }

    #[test]
    fn unpacks_what_linux_and_macos_get() {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
        let mut header = tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(0o755);
        tar.append_data(&mut header, "usr/bin/sunshine", &b"hi"[..]).unwrap();
        let packed = tar.into_inner().unwrap().finish().unwrap();
        let folder = tempfile::tempdir().unwrap();
        untar(&packed[..], folder.path(), false).unwrap();
        assert_eq!(fs::read_to_string(folder.path().join("usr/bin/sunshine")).unwrap(), "hi");
        assert!(untar(&packed[..packed.len() / 2], folder.path(), false).is_err());
    }

    fn ready(places: &Places, kind: Kind, new: &[(&str, &str)]) -> Ready {
        let live = places.downloaded(kind);
        let ready = Ready { kind, next: beside(&live, ".next"), live, kept: None };
        for (name, text) in new {
            write(&ready.next.join(name), &mut text.as_bytes(), &mut 99, true).unwrap();
        }
        ready
    }

    #[test]
    fn an_update_keeps_the_settings() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().into(), program: "".into(), settings: "".into(), signalling: 0 };
        ready(&places, Kind::Sunshine, &[("sunshine.exe", "1"), ("old.dll", "1"), ("VERSION", "1")]).install().unwrap();
        let live = places.downloaded(Kind::Sunshine);
        fs::create_dir(live.join("config")).unwrap();
        fs::write(live.join("config/a"), "mine").unwrap();
        ready(&places, Kind::Sunshine, &[("sunshine.exe", "2"), ("VERSION", "2")]).install().unwrap();
        assert_eq!(files(&live), ["VERSION", "config", "sunshine.exe"]);
        assert_eq!((places.version(Kind::Sunshine).as_str(), fs::read_to_string(live.join("config/a")).unwrap().as_str()), ("2", "mine"));

        // Punktfunk's pairings are between its files.
        let live = places.downloaded(Kind::Punktfunk);
        ready(&places, Kind::Punktfunk, &[("punktfunk-host.exe", "1"), ("VERSION", "1")]).install().unwrap();
        fs::write(live.join("paired.json"), "mine").unwrap();
        ready(&places, Kind::Punktfunk, &[("punktfunk-host.exe", "2"), ("VERSION", "2")]).install().unwrap();
        assert_eq!(files(&live), ["VERSION", "paired.json", "punktfunk-host.exe"]);
        assert_eq!(files(folder.path()), ["punktfunk", "sunshine-host"], "nothing is left lying around");

        fs::rename(places.downloaded(Kind::Sunshine), folder.path().join("sunshine-host.old")).unwrap();
        recover(&places);
        assert!(places.downloaded(Kind::Sunshine).is_dir());
    }

    /// Over the internet: `cargo test -- --ignored real_releases`.
    #[tokio::test]
    #[ignore = "downloads some hundred megabytes"]
    async fn real_releases_are_what_we_expect() {
        usbridge_core::init_tls();
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().into(), program: "".into(), settings: "".into(), signalling: 0 };
        let cloud = Cloud::new(crate::cloud::Sources::default());
        for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Usbridge && crate::cloud::asset(*k).is_some()) {
            let test = cloud.newest(kind, true, "").await.map(|r| r.version);
            let release = cloud.newest(kind, false, "").await;
            println!("{}: {:?} (test {test:?})", kind.id(), release.as_ref().map(|r| &r.version));
            // Not every release has every streamer.
            let release = match release {
                Err(CloudError::Missing(_)) => continue,
                release => release.unwrap(),
            };
            prepare(&cloud, release, &places, |_| {}).await.unwrap().install().unwrap();
            assert!(places.is_downloaded(kind));
            println!("{:?}", files(&places.downloaded(kind)));
        }
        println!("{:?}", files(folder.path()));
    }
}
