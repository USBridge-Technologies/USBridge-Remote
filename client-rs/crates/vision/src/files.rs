//! The models are not part of the installer: they are large, and only those
//! who switch them on need them. They live where the Go client has them.

use std::{env, fs, path::{Path, PathBuf}};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::{fs::File, io::AsyncWriteExt};

use crate::Error;

struct Download {
    name: &'static str,
    sha256: &'static str,
    size: u64,
}

const MODELS: [Download; 3] = [
    Download { name: "icon_detect.onnx", sha256: "2c4e4414c329a6d9dc967f2757d02c53b1bdb76d1f903e199c880c9d5ae9d515", size: 80_428_860 },
    Download { name: "dbnet.onnx", sha256: "9aae32bbd3e70ff035e493e51f15ae254a56dec923b74124199a6520605bd2cd", size: 2_434_297 },
    Download { name: "svtr.onnx", sha256: "1c8d08a309032e31df69e21ea08d8bde643e48e8d37716ed3ceac8802457a6d0", size: 8_989_019 },
];
pub const MODELS_BYTES: u64 = MODELS[0].size + MODELS[1].size + MODELS[2].size;
/// A commit, since a branch moves.
const SOURCE: &str = "https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/eee2fc418f4f462a1fd0b67b82ee3ccad0bc9028/client/internal/localui/models";
const LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so"
};

/// Where the models are, or go to, and what runs them.
#[derive(Debug, Clone, PartialEq)]
pub struct Files {
    pub models: PathBuf,
    pub library: PathBuf,
}

impl Files {
    /// Those beside the program, or else those of this user.
    pub fn find() -> Result<Self, Error> {
        let home = env::home_dir().unwrap_or_default();
        let program = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default();
        let own = home.join(".usbridge/localui");
        // The last two are inside a macOS application.
        let first = |places: [PathBuf; 3]| places.into_iter().find(|p| p.exists());
        let nvidia = cfg!(target_os = "linux") && Path::new("/proc/driver/nvidia/version").exists();
        let library = nvidia.then(|| cuda(&own.join("runtime-cuda"))).flatten().or_else(|| first([program.join(LIBRARY), program.join("../Frameworks").join(LIBRARY), own.join("runtime").join(LIBRARY)])).ok_or(Error::NoRuntime)?;
        let models = own.join("models");
        let models = first([program.join("localui/models"), program.join("../Resources/localui/models"), models.clone()]).unwrap_or(models);
        Ok(Self { models, library })
    }
}

/// The runtime for NVIDIA cards, if this user has it: the one packed with the
/// program is for Intel's (client/scripts/fetch_onnxruntime_cuda.sh).
fn cuda(folder: &Path) -> Option<PathBuf> {
    let names = fs::read_dir(folder).ok()?.flatten().map(|f| f.path());
    // Its version may be in its name.
    let library = names.filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(LIBRARY))).min()?;
    folder.join("libonnxruntime_providers_cuda.so").exists().then_some(library)
}

fn is_there(folder: &Path, model: &Download) -> bool {
    fs::metadata(folder.join(model.name)).is_ok_and(|m| m.len() == model.size)
}

/// How many bytes `download` would get.
pub fn missing(files: &Files) -> u64 {
    MODELS.iter().filter(|m| !is_there(&files.models, m)).map(|m| m.size).sum()
}

/// Gets those that are not there. `progress` hears how many bytes came. Needs
/// the TLS of the core set up.
pub async fn download(files: &Files, progress: impl Fn(u64)) -> Result<(), Error> {
    download_from(SOURCE, &MODELS, &files.models, progress).await.map_err(|e| Error::Download(e.to_string()))
}

async fn download_from(source: &str, models: &[Download], folder: &Path, progress: impl Fn(u64)) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fs::create_dir_all(folder)?;
    let mut came = 0;
    for model in models.iter().filter(|m| !is_there(folder, m)) {
        // One that is not whole never has the name of a model.
        let part = tempfile_in(folder, model.name);
        let result = fetch(&format!("{source}/{}", model.name), &part, model, &mut came, &progress).await;
        let result = result.and_then(|()| Ok(fs::rename(&part, folder.join(model.name))?));
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result?;
    }
    Ok(())
}

/// Another client may be getting the same.
fn tempfile_in(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.part-{}", std::process::id()))
}

async fn fetch(url: &str, to: &Path, model: &Download, came: &mut u64, progress: &impl Fn(u64)) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut stream = reqwest::get(url).await?.error_for_status()?.bytes_stream();
    let (mut file, mut hash, mut size) = (File::create(to).await?, Sha256::new(), 0);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        size += chunk.len() as u64;
        if size > model.size {
            break;
        }
        file.write_all(&chunk).await?;
        hash.update(&chunk);
        *came += chunk.len() as u64;
        progress(*came);
    }
    file.flush().await?;
    if hex::encode(hash.finalize()) != model.sha256 {
        return Err(format!("{} is not the file it should be", model.name).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use tokio::{io::AsyncReadExt, net::TcpListener};

    use super::*;

    /// Gives everyone `model`.
    async fn serve() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let _ = stream.read(&mut [0; 1024]).await;
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nmodel").await;
            }
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn only_the_right_file_gets_its_name() {
        let _ = rustls_provider();
        let (source, folder) = (serve().await, tempfile::tempdir().unwrap());
        let sha256 = "9372c470eeadd5ecd9c3c74c2b3cb633f8e2f2fad799250a0f70d652b6b825e4";
        let right = Download { name: "a.onnx", sha256, size: 5 };
        let came = AtomicU64::new(0);
        download_from(&source, std::slice::from_ref(&right), folder.path(), |n| came.store(n, Ordering::Relaxed)).await.unwrap();
        assert!(is_there(folder.path(), &right) && came.into_inner() == 5);
        // Another picture of the same size, and one that is too long.
        for (sha256, size) in [("00", 5), (sha256, 3)] {
            let wrong = Download { name: "b.onnx", sha256, size };
            assert!(download_from(&source, &[wrong], folder.path(), |_| ()).await.is_err());
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "nothing half done stays");
    }

    fn rustls_provider() -> Result<(), ()> {
        rustls::crypto::aws_lc_rs::default_provider().install_default().map_err(|_| ())
    }
}
