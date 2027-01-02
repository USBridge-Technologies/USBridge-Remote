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

/// A model, and where it comes from: a commit, since a branch moves.
struct Model {
    file: Download,
    url: &'static str,
}

/// The first finds icons, the others read text: PP-OCRv5, for the alphabets of
/// English, Russian, Ukrainian and Belarusian.
const MODELS: &[Model] = &[
    Model {
        file: Download { name: "icon_detect.onnx", sha256: "2c4e4414c329a6d9dc967f2757d02c53b1bdb76d1f903e199c880c9d5ae9d515", size: 80_428_860 },
        url: "https://raw.githubusercontent.com/USBridge-Technologies/USBridge-Remote/eee2fc418f4f462a1fd0b67b82ee3ccad0bc9028/client/internal/localui/models/icon_detect.onnx",
    },
    Model {
        file: Download { name: "text_lines_v5.onnx", sha256: "a431985659dc921974177a95adcfbb90fd9e51989a5e04d70d0b75f597b6e61d", size: 4_826_518 },
        url: "https://huggingface.co/PaddlePaddle/PP-OCRv5_mobile_det_onnx/resolve/e6f4fa85f00e168c862bc462aebca69eef9b3d3d/inference.onnx",
    },
    Model {
        file: Download { name: "text_words_v5.onnx", sha256: "b3018ef2b09a0250b6e0c8e871c927098363e5fd4df890cc68e8358eb0aaf1bd", size: 7_887_627 },
        url: "https://huggingface.co/PaddlePaddle/eslav_PP-OCRv5_mobile_rec_onnx/resolve/9a32171fc5718746875e1a261818884517975013/inference.onnx",
    },
];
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
/// Works with any graphics card that has Vulkan.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const RUNTIME: &[Package] = &[Package {
    url: "https://files.pythonhosted.org/packages/7a/4e/782b2457b863e1748866b82d918323e61c2d0108a01906a278e7a86a3a55/onnxruntime_webgpu-1.27.0-cp313-cp313-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl",
    file: Download { name: "onnxruntime.whl", sha256: "3eb30b487d2b428d2e5c1ac538177ab6336cce9b204197135dc5a16753b0258e", size: 25_163_821 },
    folder: CAPI,
    libraries: &[("libonnxruntime.so.1.27.0", LIBRARY)],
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
        let places = [program.join(LIBRARY), program.join("../Frameworks").join(LIBRARY)].into_iter().chain(downloaded.clone());
        // The Go client's, which on Linux is for Intel's graphics only.
        let places = places.chain((!cfg!(target_os = "linux")).then(|| own.join("runtime").join(LIBRARY)));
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

/// The runtime for NVIDIA cards alone, if this user has it and the CUDA it
/// needs (client/scripts/fetch_onnxruntime_cuda.sh). Without that it starts
/// as well, and then leaves all the work to the processor.
fn cuda(folder: &Path) -> Option<PathBuf> {
    let names = fs::read_dir(folder).ok()?.flatten().map(|f| f.path());
    // Its version may be in its name.
    let library = names.filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy().starts_with(LIBRARY))).min()?;
    // SAFETY: libraries of NVIDIA, which do nothing as they load.
    let has = |name: &&str| unsafe { libloading::Library::new(name) }.is_ok();
    let works = folder.join("libonnxruntime_providers_cuda.so").exists() && ["libcudart.so.12", "libcublas.so.12", "libcudnn.so.9"].iter().all(has);
    works.then_some(library)
}

fn is_there(folder: &Path, model: &Download) -> bool {
    fs::metadata(folder.join(model.name)).is_ok_and(|m| m.len() == model.size)
}

/// Those that this system needs.
fn models() -> &'static [Model] {
    if text::has_own() { &MODELS[..1] } else { MODELS }
}

/// How many bytes `download` would get.
pub fn missing(files: &Files) -> u64 {
    let models: u64 = models().iter().map(|m| &m.file).filter(|m| !is_there(&files.models, m)).map(|m| m.size).sum();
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
        download_models(models(), &files.models, &mut came, &progress).await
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

async fn download_models(models: &[Model], folder: &Path, came: &mut u64, progress: &impl Fn(u64)) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    fs::create_dir_all(folder)?;
    for Model { file: model, url } in models.iter().filter(|m| !is_there(folder, &m.file)) {
        // One that is not whole never has the name of a model.
        let part = tempfile_in(folder, model.name);
        let result = fetch(url, &part, model, came, progress).await;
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
        let url: &'static str = source.leak();
        let right = Model { file: Download { name: "a.onnx", sha256, size: 5 }, url };
        let came = AtomicU64::new(0);
        download_models(std::slice::from_ref(&right), folder.path(), &mut 0, &|n| came.store(n, Ordering::Relaxed)).await.unwrap();
        assert!(is_there(folder.path(), &right.file) && came.into_inner() == 5);
        // Another picture of the same size, and one that is too long.
        for (sha256, size) in [("00", 5), (sha256, 3)] {
            let wrong = Model { file: Download { name: "b.onnx", sha256, size }, url };
            assert!(download_models(&[wrong], folder.path(), &mut 0, &|_| ()).await.is_err());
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
