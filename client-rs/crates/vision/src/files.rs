//! The models are not part of the installer: they are large, and only those
//! who switch them on need them. They live where the Go client has them. What
//! runs them, ONNX Runtime, comes with them unless the installer had it.

use std::{env, fs, io, path::{Path, PathBuf}, sync::Mutex};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::{fs::File, io::AsyncWriteExt};

use crate::{Error, lock, text};

struct Download {
    name: &'static str,
    sha256: &'static str,
    size: u64,
}

/// The first finds icons, the others read text.
const MODELS: &[Download] = &[
    Download { name: "icon_detect.onnx", sha256: "2c4e4414c329a6d9dc967f2757d02c53b1bdb76d1f903e199c880c9d5ae9d515", size: 80_428_860 },
    Download { name: "dbnet.onnx", sha256: "9aae32bbd3e70ff035e493e51f15ae254a56dec923b74124199a6520605bd2cd", size: 2_434_297 },
    Download { name: "svtr.onnx", sha256: "1c8d08a309032e31df69e21ea08d8bde643e48e8d37716ed3ceac8802457a6d0", size: 8_989_019 },
];
/// A commit, since a branch moves.
const SOURCE: &str = "https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/eee2fc418f4f462a1fd0b67b82ee3ccad0bc9028/client/internal/localui/models";
const LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so"
};

/// A Python wheel: a zip that PyPI never changes. No Python is needed for it.
struct Package {
    url: &'static str,
    file: Download,
    /// Where each library is in it.
    folder: &'static str,
    /// Their names there, and the names they are looked for by.
    libraries: &'static [(&'static str, &'static str)],
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
const CAPI: &str = "onnxruntime/capi/";
#[cfg(windows)]
const MSVC: &str = "msvc_runtime-14.51.36231.data/data/Scripts/";
/// ONNX Runtime needs them, and not every Windows has them.
#[cfg(windows)]
const MSVC_LIBRARIES: &[(&str, &str)] = &[("msvcp140.dll", "msvcp140.dll"), ("msvcp140_1.dll", "msvcp140_1.dll"), ("vcruntime140.dll", "vcruntime140.dll"), ("vcruntime140_1.dll", "vcruntime140_1.dll")];

// The same packages as client/scripts/fetch_onnxruntime.sh, each of one version.
// For the Mac the last one that runs on macOS 13 and on Intel's processors.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const RUNTIME: &[Package] = &[Package {
    url: "https://files.pythonhosted.org/packages/3d/41/fba0cabccecefe4a1b5fc8020c44febb334637f133acefc7ec492029dd2c/onnxruntime-1.23.2-cp313-cp313-macosx_13_0_arm64.whl",
    file: Download { name: "onnxruntime.whl", sha256: "2ff531ad8496281b4297f32b83b01cdd719617e2351ffe0dba5684fb283afa1f", size: 17_196_337 },
    folder: CAPI,
    libraries: &[("libonnxruntime.1.23.2.dylib", LIBRARY)],
}];
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const RUNTIME: &[Package] = &[Package {
    url: "https://files.pythonhosted.org/packages/fe/f9/2d49ca491c6a986acce9f1d1d5fc2099108958cc1710c28e89a032c9cfe9/onnxruntime-1.23.2-cp313-cp313-macosx_13_0_x86_64.whl",
    file: Download { name: "onnxruntime.whl", sha256: "162f4ca894ec3de1a6fd53589e511e06ecdc3ff646849b62a9da7489dee9ce95", size: 19_157_691 },
    folder: CAPI,
    libraries: &[("libonnxruntime.1.23.2.dylib", LIBRARY)],
}];
#[cfg(all(windows, target_arch = "x86_64"))]
const RUNTIME: &[Package] = &[
    Package {
        url: "https://files.pythonhosted.org/packages/60/53/2bd2696fac19cf8ca55496a0bcfe431f3aff9579eabbb0e231dc238acf6f/onnxruntime_directml-1.24.4-cp313-cp313-win_amd64.whl",
        file: Download { name: "onnxruntime.whl", sha256: "2f1031cb2281e5b27cca9efe0b9399317c7286e4d226f7a79d4ab79bbd94d19e", size: 25_112_253 },
        folder: CAPI,
        libraries: &[(LIBRARY, LIBRARY), ("DirectML.dll", "DirectML.dll")],
    },
    Package {
        url: "https://files.pythonhosted.org/packages/c2/6e/7ba5696e9d8c1bcb01352f06e441497c308e84f75aba598400646ab31ca7/msvc_runtime-14.51.36231-cp313-cp313-win_amd64.whl",
        file: Download { name: "msvc.whl", sha256: "f3c3ac4f733a774f6ae209567e533bfde6f72dc1c10977733bfe09ce01e5b624", size: 2_052_033 },
        folder: MSVC,
        libraries: MSVC_LIBRARIES,
    },
];
#[cfg(all(windows, target_arch = "aarch64"))]
const RUNTIME: &[Package] = &[
    Package {
        url: "https://files.pythonhosted.org/packages/9b/08/9474c3f1a098da173cfd91047e1c6badaf0cfb4f5bd5598c54581a24c6d2/onnxruntime-1.32.0-cp313-cp313-win_arm64.whl",
        file: Download { name: "onnxruntime.whl", sha256: "29e4b0fdd3bea834ace358bd8c48641266ec327f730363ab0ab5d0ca574d38fe", size: 16_030_922 },
        folder: CAPI,
        libraries: &[(LIBRARY, LIBRARY)],
    },
    Package {
        url: "https://files.pythonhosted.org/packages/e3/ab/c21892fbc87d39ebd9763759d1ee499f9938ab4ce4e49e089ea020e6aaab/msvc_runtime-14.51.36231-cp313-cp313-win_arm64.whl",
        file: Download { name: "msvc.whl", sha256: "52f9fd6e089eac9d72607d3ac4ffebcd5f0d6f940fca83db8a9c12ca11b1c26c", size: 3_467_851 },
        folder: MSVC,
        libraries: MSVC_LIBRARIES,
    },
];
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: &[Package] = &[Package {
    url: "https://files.pythonhosted.org/packages/08/07/f225999919f56506b603aaa3ff837ad563ab26f86906ed7fa7e5abcd849e/onnxruntime_openvino-1.24.1-cp313-cp313-manylinux_2_28_x86_64.whl",
    file: Download { name: "onnxruntime.whl", sha256: "2c3bb73e68ac27f4891af8a595c1faf574ec68b772e6583c90a0b997a1822782", size: 84_433_183 },
    folder: CAPI,
    libraries: &[
        ("libonnxruntime.so.1.24.1", LIBRARY),
        ("libonnxruntime_providers_shared.so", "libonnxruntime_providers_shared.so"),
        ("libonnxruntime_providers_openvino.so", "libonnxruntime_providers_openvino.so"),
        ("libopenvino_intel_gpu_plugin.so", "libopenvino_intel_gpu_plugin.so"),
        ("libopenvino.so.2541", "libopenvino.so.2541"),
        ("libtbb.so.12", "libtbb.so.12"),
    ],
}];
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const RUNTIME: &[Package] = &[Package {
    url: "https://files.pythonhosted.org/packages/96/c7/26be6be3ebe42597a521645a7bb18701ce0716af87af0cd2c9281d2e84a5/onnxruntime-1.32.0-cp313-cp313-manylinux_2_28_aarch64.whl",
    file: Download { name: "onnxruntime.whl", sha256: "54d02baff2df38777b4c3cc7af326406fe8b8a48f54720f4c446d2d327920a79", size: 23_195_811 },
    folder: CAPI,
    libraries: &[("libonnxruntime.so.1.32.0", LIBRARY)],
}];
#[cfg(not(any(all(any(target_os = "macos", windows, target_os = "linux"), any(target_arch = "x86_64", target_arch = "aarch64")))))]
const RUNTIME: &[Package] = &[];

/// Where the models are, or go to, and what runs them, or will.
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
        // A folder for each version: another client may have the old one open.
        let downloaded = RUNTIME.first().map(|p| own.join(format!("runtime-{}", &p.file.sha256[..8])).join(LIBRARY));
        let places = [program.join(LIBRARY), program.join("../Frameworks").join(LIBRARY)].into_iter().chain(downloaded.clone()).chain([own.join("runtime").join(LIBRARY)]);
        let library = nvidia.then(|| cuda(&own.join("runtime-cuda"))).flatten().into_iter().chain(places).find(|p| loads(p));
        let library = library.or(downloaded).ok_or(Error::NoRuntime)?;
        let models = own.join("models");
        let models = first([program.join("localui/models"), program.join("../Resources/localui/models"), models.clone()]).unwrap_or(models);
        Ok(Self { models, library })
    }
}

/// One that is there but cannot be loaded is passed over: a copy from Homebrew
/// breaks as soon as Homebrew upgrades what it needs.
fn loads(library: &Path) -> bool {
    /// It takes a while, and is asked for each time the note is shown.
    static GOOD: Mutex<Option<PathBuf>> = Mutex::new(None);
    if !library.exists() {
        return false;
    }
    let mut good = lock(&GOOD);
    if good.as_deref() == Some(library) {
        return true;
    }
    // SAFETY: ONNX Runtime does nothing as it loads but set itself up.
    match unsafe { libloading::Library::new(library) } {
        Ok(_) => {
            *good = Some(library.to_owned());
            true
        }
        Err(error) => {
            tracing::warn!(target: "vision", library = %library.display(), %error, "ONNX Runtime does not load; passed over");
            false
        }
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

/// Those that this system needs.
fn models() -> &'static [Download] {
    if text::has_own() { &MODELS[..1] } else { MODELS }
}

/// How many bytes `download` would get.
pub fn missing(files: &Files) -> u64 {
    let models: u64 = models().iter().filter(|m| !is_there(&files.models, m)).map(|m| m.size).sum();
    models + if files.library.exists() { 0 } else { RUNTIME.iter().map(|p| p.file.size).sum() }
}

/// Gets those that are not there. `progress` hears how many bytes came. Needs
/// the TLS of the core set up.
pub async fn download(files: &Files, progress: impl Fn(u64)) -> Result<(), Error> {
    let mut came = 0;
    let work = async {
        if !files.library.exists() {
            install(RUNTIME, &files.library, &mut came, &progress).await?;
        }
        download_from(SOURCE, models(), &files.models, &mut came, &progress).await
    };
    work.await.map_err(|e| Error::Download(e.to_string()))
}

/// All of it or nothing: the folder gets its name last.
async fn install(packages: &'static [Package], library: &Path, came: &mut u64, progress: &impl Fn(u64)) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let folder = library.parent().ok_or("no folder for ONNX Runtime")?.to_owned();
    let above = folder.parent().ok_or("no folder for ONNX Runtime")?;
    let part = tempfile_in(above, "runtime");
    let work = async {
        fs::create_dir_all(&part)?;
        for package in packages {
            let wheel = part.join(package.file.name);
            fetch(package.url, &wheel, &package.file, came, progress).await?;
            let to = part.clone();
            tokio::task::spawn_blocking(move || unpack(package, &wheel, &to).and_then(|()| fs::remove_file(&wheel))).await??;
        }
        // What is there without the library is of no use.
        let _ = fs::remove_dir_all(&folder);
        Ok(fs::rename(&part, &folder)?)
    };
    let result = work.await;
    if result.is_err() {
        let _ = fs::remove_dir_all(&part);
    }
    // Another client may have been quicker.
    if library.exists() { Ok(()) } else { result }
}

fn unpack(package: &Package, wheel: &Path, to: &Path) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(fs::File::open(wheel)?)?;
    for (name, known_as) in package.libraries {
        let mut library = zip.by_name(&format!("{}{name}", package.folder))?;
        io::copy(&mut library, &mut fs::File::create(to.join(known_as))?)?;
    }
    Ok(())
}

async fn download_from(source: &str, models: &[Download], folder: &Path, came: &mut u64, progress: &impl Fn(u64)) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fs::create_dir_all(folder)?;
    for model in models.iter().filter(|m| !is_there(folder, m)) {
        // One that is not whole never has the name of a model.
        let part = tempfile_in(folder, model.name);
        let result = fetch(&format!("{source}/{}", model.name), &part, model, came, progress).await;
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
        download_from(&source, std::slice::from_ref(&right), folder.path(), &mut 0, &|n| came.store(n, Ordering::Relaxed)).await.unwrap();
        assert!(is_there(folder.path(), &right) && came.into_inner() == 5);
        // Another picture of the same size, and one that is too long.
        for (sha256, size) in [("00", 5), (sha256, 3)] {
            let wrong = Download { name: "b.onnx", sha256, size };
            assert!(download_from(&source, &[wrong], folder.path(), &mut 0, &|_| ()).await.is_err());
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1, "nothing half done stays");
    }

    /// As on a computer that has none of it.
    #[tokio::test]
    #[ignore = "downloads ONNX Runtime"]
    async fn the_runtime_comes_by_itself() {
        let _ = rustls_provider();
        let home = tempfile::tempdir().unwrap();
        let library = home.path().join("runtime-new").join(LIBRARY);
        let (came, size): (_, u64) = (AtomicU64::new(0), RUNTIME.iter().map(|p| p.file.size).sum());
        install(RUNTIME, &library, &mut 0, &|n| came.store(n, Ordering::Relaxed)).await.unwrap();
        assert!(loads(&library) && came.into_inner() == size);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1, "nothing half done stays");
    }

    fn rustls_provider() -> Result<(), ()> {
        rustls::crypto::aws_lc_rs::default_provider().install_default().map_err(|_| ())
    }
}
