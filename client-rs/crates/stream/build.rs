//! Builds the C streaming code the Go client uses, from where it lives.
//!
//! Both clients share it until the Go one is retired; then the sources move
//! here and `extract_preamble` goes away.

use std::{env, fs, path::{Path, PathBuf}, process::Command};

fn main() {
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if target == "windows" {
        windows(&Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../../client"));
    }
}

/// The C code in the comment above `import "C"` of a Go file.
fn extract_preamble(go: &Path) -> String {
    println!("cargo:rerun-if-changed={}", go.display());
    let source = fs::read_to_string(go).unwrap_or_else(|e| panic!("{}: {e}", go.display())).replace("\r\n", "\n");
    let (before, _) = source.split_once("*/\nimport \"C\"").expect("a cgo preamble");
    let (_, preamble) = before.split_once("/*\n").expect("the start of the preamble");
    preamble.lines().map(|line| if line.trim_start().starts_with("#cgo") { "\n".into() } else { format!("{line}\n") }).collect()
}

fn c_files(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display()));
    let mut files: Vec<_> = entries.map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "c")).collect();
    files.sort();
    files
}

/// moonlight-common-c with its ENet and error correction, as its CMakeLists.txt
/// builds them.
fn moonlight(folder: &Path, includes: &[PathBuf]) {
    println!("cargo:rerun-if-changed={}", folder.join("src").display());
    cc::Build::new()
        .files(c_files(&folder.join("src")))
        .files(c_files(&folder.join("enet")))
        .files(["rs.c", "deps/obl/oblas_common.c", "deps/obl/oblas_lite.c"].map(|name| folder.join("nanors").join(name)))
        .includes(["src", "enet/include", "nanors", "nanors/deps", "nanors/deps/obl"].map(|name| folder.join(name)))
        .includes(includes)
        .define("HAS_SOCKLEN_T", None)
        .define("HAS_QOS_FLOWID", None)
        .define("HAS_PQOS_FLOWID", None)
        .define("NDEBUG", None)
        .opt_level(2)
        .warnings(false)
        .compile("usbridge-moonlight");
}

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(output.status.success(), "{command:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// The archives client/scripts/build_pyrowave_windows.sh builds.
///
/// Not the one it merges them into: `ld -r` leaves that with a broken table of
/// unwind entries, and any panic in the finished program can then crash it.
fn pyrowave(folder: &Path, out: &Path) {
    let volk = folder.join("Granite/third_party/libgranite-volk.a");
    // Its Vulkan functions would stand in for those of vulkan-1.dll.
    let renames: String = run(Command::new("nm").args(["-g", "--defined-only"]).arg(&volk))
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .filter(|name| name.starts_with("vk") || name.starts_with("volk"))
        .map(|name| format!("{name} pw_{name}\n"))
        .collect();
    let list = out.join("volk_symbols.txt");
    fs::write(&list, renames).unwrap();
    // Each before those it uses.
    let archives = [
        "libpyrowave-capi.a",
        "pyrowave/libpyrowave.a",
        "Granite/vulkan/libgranite-vulkan.a",
        "Granite/util/libgranite-util.a",
        "Granite/math/libgranite-math.a",
        "Granite/third_party/libgranite-volk.a",
    ];
    println!("cargo:rustc-link-search=native={}", out.display());
    for archive in archives {
        let from = folder.join(archive);
        println!("cargo:rerun-if-changed={}", from.display());
        let name = format!("usbridge-{}", from.file_stem().unwrap().to_str().unwrap().trim_start_matches("lib"));
        run(Command::new("objcopy").arg("--redefine-syms").arg(&list).arg(&from).arg(out.join(format!("lib{name}.a"))));
        println!("cargo:rustc-link-lib=static={name}");
    }
}

fn windows(client: &Path) {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let service = client.join("internal/service");
    fs::write(out.join("session_preamble.h"), extract_preamble(&service.join("moonlight_cgo_windows.go"))).unwrap();

    println!("cargo:rerun-if-env-changed=FFMPEG_ROOT");
    let mut config = pkg_config::Config::new();
    // The minimal FFmpeg of client/scripts/build_ffmpeg_windows.sh, for releases.
    if let Ok(root) = env::var("FFMPEG_ROOT") {
        println!("cargo:rustc-link-search=native={root}/lib");
        config.statik(true);
    }
    config.cargo_metadata(false);
    let libraries: Vec<_> = ["libavcodec", "libswscale", "libavutil", "opus", "openssl"]
        .iter()
        .map(|name| config.probe(name).unwrap_or_else(|e| panic!("{e}")))
        .collect();

    let sources = [
        "vk_video_impl_windows.c",
        "vk_hwdev_bridge_windows.c",
        "d3d11_interop_windows.c",
        "dx_present_windows.c",
        "gl_video_impl_windows.c",
        "pyrowave_decode_windows.c",
        "net_graph_stats_windows.c",
        "phase_report.c",
        "bench_frames.c",
        "audio_level.c",
    ];
    let includes: Vec<_> = libraries.iter().flat_map(|l| l.include_paths.clone()).collect();
    let mut build = cc::Build::new();
    build
        .file("native/session_windows.c")
        .files(sources.map(|name| service.join(name)))
        .file(client.join("internal/gui/controller/mouse_capture_windows.c"))
        .include(&out)
        .include(&service)
        .include(client.join("moonlight-common-c/src"))
        .include(client.join("moonlight-common-c/enet/include"))
        .include(client.join("third_party/pyrowave/vendor/pyrowave"))
        .includes(&includes)
        // Conversion loops here are too slow unoptimised, even for development.
        .opt_level(2)
        .warnings(false)
        .compile("usbridge-stream-native");
    // After its user: the linker resolves names in this order.
    moonlight(&client.join("moonlight-common-c"), &includes);
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed={}", service.display());

    pyrowave(&client.join("third_party/pyrowave/build-win"), &out);
    for library in &libraries {
        for path in &library.link_paths {
            println!("cargo:rustc-link-search=native={}", path.display());
        }
        for name in &library.libs {
            println!("cargo:rustc-link-lib={name}");
        }
    }
    let system = [
        "stdc++", "vulkan-1", "gdi32", "user32", "dwmapi", "ws2_32", "winmm", "ole32", "oleaut32", "uuid", "mfplat", "mfuuid", "d3d11", "dxgi",
    ];
    for name in system {
        println!("cargo:rustc-link-lib={name}");
    }
}
