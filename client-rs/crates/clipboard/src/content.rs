//! What a clipboard holds, and how files travel between two of them.

use std::{fs, io::{self, Read}, path::{Component, Path, PathBuf}};

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub name: String,
    /// Of a folder: everything in it, as a tar archive.
    pub data: Vec<u8>,
    pub is_folder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// A PNG file.
    Image(Vec<u8>),
    Files(Vec<File>),
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, "this is too large for the clipboard")
}

impl Content {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Image(_) => "image",
            Self::Files(_) => "file",
        }
    }

    pub fn size(&self) -> u64 {
        match self {
            Self::Text(text) => text.len() as u64,
            Self::Image(png) => png.len() as u64,
            Self::Files(files) => files.iter().map(|f| f.data.len() as u64).sum(),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Text(text) => text.is_empty(),
            Self::Image(png) => png.is_empty(),
            Self::Files(files) => files.is_empty(),
        }
    }

    /// Both sides count it the same way.
    pub fn hash(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(self.kind());
        match self {
            Self::Text(text) => hash.update(text),
            Self::Image(png) => hash.update(png),
            Self::Files(files) => {
                for file in files {
                    hash.update(&file.name);
                    hash.update([u8::from(file.is_folder)]);
                    hash.update(&file.data);
                }
            }
        }
        hex::encode(hash.finalize())
    }
}

/// All files in one piece: the length of the name, the name, whether it is a
/// folder, the length of the data, the data.
pub fn encode(files: &[File]) -> Vec<u8> {
    let mut all = Vec::with_capacity(files.iter().map(|f| f.data.len() + f.name.len() + 13).sum());
    for file in files {
        all.extend((file.name.len() as u32).to_be_bytes());
        all.extend(file.name.as_bytes());
        all.push(file.is_folder.into());
        all.extend((file.data.len() as u64).to_be_bytes());
        all.extend(&file.data);
    }
    all
}

pub fn decode(mut all: &[u8]) -> io::Result<Vec<File>> {
    fn take<'a>(all: &mut &'a [u8], length: u64) -> io::Result<&'a [u8]> {
        let length = usize::try_from(length).ok().filter(|l| *l <= all.len()).ok_or_else(|| invalid("the files are cut off"))?;
        let (part, rest) = all.split_at(length);
        *all = rest;
        Ok(part)
    }
    let number = |bytes: &[u8]| bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b));
    let mut files = Vec::new();
    while !all.is_empty() {
        let length = number(take(&mut all, 4)?);
        let name = String::from_utf8_lossy(take(&mut all, length)?).into_owned();
        let is_folder = take(&mut all, 1)? == [1];
        let length = number(take(&mut all, 8)?);
        files.push(File { name, data: take(&mut all, length)?.to_vec(), is_folder });
    }
    Ok(files)
}

/// Reads files, unless they are larger than `limit` together. What cannot be
/// read is left out.
pub fn load(paths: &[PathBuf], limit: u64) -> io::Result<Vec<File>> {
    let (mut files, mut left) = (Vec::new(), limit);
    for path in paths {
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let is_folder = path.is_dir();
        let data = if is_folder { pack(path, left) } else { read(path, left) };
        match data {
            Ok(data) => {
                left = left.saturating_sub(data.len() as u64);
                files.push(File { name, data, is_folder });
            }
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => return Err(error),
            Err(error) => tracing::warn!(target: "clipboard", %error, "a file is left out"),
        }
    }
    Ok(files)
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    fs::File::open(path)?.take(limit.saturating_add(1)).read_to_end(&mut data)?;
    if data.len() as u64 > limit { Err(too_large()) } else { Ok(data) }
}

/// Links are left out: they could lead anywhere.
fn pack(folder: &Path, limit: u64) -> io::Result<Vec<u8>> {
    fn add(archive: &mut tar::Builder<Vec<u8>>, folder: &Path, inside: &Path, limit: u64) -> io::Result<()> {
        for entry in fs::read_dir(folder)?.flatten() {
            let (path, inside) = (entry.path(), inside.join(entry.file_name()));
            let Ok(about) = entry.metadata() else { continue };
            let mut header = tar::Header::new_gnu();
            header.set_metadata_in_mode(&about, tar::HeaderMode::Complete);
            if about.is_dir() {
                archive.append_data(&mut header, &inside, io::empty())?;
                // A folder nobody may look into stays empty.
                match add(archive, &path, &inside, limit) {
                    Err(error) if error.kind() != io::ErrorKind::PermissionDenied => return Err(error),
                    _ => {}
                }
            } else if about.is_file() {
                let data = match read(&path, limit.saturating_sub(archive.get_ref().len() as u64)) {
                    Err(error) if error.kind() == io::ErrorKind::FileTooLarge => return Err(error),
                    Err(_) => continue,
                    Ok(data) => data,
                };
                header.set_size(data.len() as u64);
                archive.append_data(&mut header, &inside, &data[..])?;
            }
        }
        Ok(())
    }
    let mut archive = tar::Builder::new(Vec::new());
    add(&mut archive, folder, Path::new(""), limit)?;
    archive.into_inner()
}

fn unpack(data: &[u8], folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    for entry in tar::Archive::new(data).entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        // Nothing gets out of the folder, nor into a hidden part of a file.
        let inside = path.components().all(|c| match c {
            Component::Normal(name) => !cfg!(windows) || !name.to_string_lossy().contains(':'),
            Component::CurDir => true,
            _ => false,
        });
        if !inside {
            continue;
        }
        let path = folder.join(path);
        match entry.header().entry_type() {
            tar::EntryType::Directory => fs::create_dir_all(&path)?,
            tar::EntryType::Regular => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                io::copy(&mut entry, &mut fs::File::create(&path)?)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// A name from the other side, made harmless.
fn safe(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    // Windows drops dots and spaces at the end.
    match name.trim_end_matches(['.', ' ']) {
        "" => "file".into(),
        name => name.into(),
    }
}

/// Puts files into a folder. Two of the same name both stay.
pub fn store(files: &[File], folder: &Path) -> io::Result<Vec<PathBuf>> {
    files.iter().map(|file| {
        let name = safe(&file.name);
        let path = (1..).map(|n| folder.join(if n == 1 { name.clone() } else { format!("{n} {name}") })).find(|p| !p.exists()).unwrap_or_default();
        if file.is_folder { unpack(&file.data, &path)? } else { fs::write(&path, &file.data)? }
        Ok(path)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, data: &[u8]) -> File {
        File { name: name.into(), data: data.into(), is_folder: false }
    }

    #[test]
    fn files_travel_in_one_piece() {
        let files = [file("a.txt", b"one"), File { is_folder: true, ..file("папка", b"") }];
        let all = encode(&files);
        assert_eq!(all[..10], [0, 0, 0, 5, b'a', b'.', b't', b'x', b't', 0]);
        assert_eq!(decode(&all).unwrap(), files);
        assert!(decode(&all[..all.len() - 1]).is_err());
        assert!(decode(&[0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255]).is_err(), "says it is huge");
        // As the Go side counts it.
        assert_eq!(Content::Text("hi".into()).hash(), hex::encode(Sha256::digest(b"texthi")));
    }

    #[test]
    fn a_folder_comes_back_whole() {
        let from = tempfile::tempdir().unwrap();
        let folder = from.path().join("things");
        fs::create_dir_all(folder.join("deep/empty")).unwrap();
        fs::write(folder.join("deep/file.txt"), b"content").unwrap();
        let paths = [folder, from.path().join("missing")];
        let files = load(&paths, 1 << 20).unwrap();
        assert_eq!(files.len(), 1);
        let to = tempfile::tempdir().unwrap();
        let twice = [files[0].clone(), files[0].clone()];
        let stored = store(&twice, to.path()).unwrap();
        assert_eq!(stored, [to.path().join("things"), to.path().join("2 things")]);
        assert_eq!(fs::read(stored[1].join("deep/file.txt")).unwrap(), b"content");
        assert!(stored[0].join("deep/empty").is_dir());
        assert_eq!(load(&paths, 5).unwrap_err().kind(), io::ErrorKind::FileTooLarge);
    }

    #[test]
    fn nothing_gets_out_of_the_folder() {
        let mut archive = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        // `set_path` would refuse it.
        header.as_mut_bytes()[..11].copy_from_slice(b"../evil.txt");
        header.set_cksum();
        archive.append(&header, &b"evil"[..]).unwrap();
        let archive = archive.into_inner().unwrap();
        let to = tempfile::tempdir().unwrap();
        let files = [File { is_folder: true, ..file("..", &archive) }, file("../x", b"1"), file("C:\\y. ", b"2")];
        let names: Vec<_> = store(&files, to.path()).unwrap().into_iter().map(|p| p.file_name().unwrap().to_owned()).collect();
        assert_eq!(names, ["file", ".._x", "C__y"]);
        assert_eq!(fs::read_dir(to.path()).unwrap().count(), 3);
    }
}
