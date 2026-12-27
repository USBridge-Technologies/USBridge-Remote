//! Builds the C streaming code the Go client uses, from where it lives.
//!
//! Both clients share it until the Go one is retired; then the sources move
//! here and `extract_preamble` goes away.

use std::{env, fs, path::{Path, PathBuf}, process::Command};

fn main() {
    let client = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../../client");
    match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "windows" => windows(&client),
        "android" => android(&client),
        "macos" => macos(&client),
        "ios" => ios(&client),
        "linux" => linux(&client),
        _ => {}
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
fn moonlight(folder: &Path, includes: &[PathBuf], defines: &[&str]) {
    println!("cargo:rerun-if-changed={}", folder.join("src").display());
    cc::Build::new()
        .files(c_files(&folder.join("src")))
        .files(c_files(&folder.join("enet")))
        .files(["rs.c", "deps/obl/oblas_common.c", "deps/obl/oblas_lite.c"].map(|name| folder.join("nanors").join(name)))
        .includes(["src", "enet/include", "nanors", "nanors/deps", "nanors/deps/obl"].map(|name| folder.join(name)))
        .includes(includes)
        .define("HAS_SOCKLEN_T", None)
        .define("NDEBUG", None)
        .flags(defines.iter().map(|name| format!("-D{name}")))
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

    let devices = client.join("internal/platform");
    fs::write(out.join("mic_preamble.h"), extract_preamble(&devices.join("uplink_mic_windows.go"))).unwrap();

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
        .files(["native/session_windows.c", "native/uplink_windows.c"])
        .file(devices.join("uplink_camera_windows.c"))
        .files(sources.map(|name| service.join(name)))
        .file(client.join("internal/gui/controller/mouse_capture_windows.c"))
        .include(&out)
        .include(&devices)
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
    moonlight(&client.join("moonlight-common-c"), &includes, &["HAS_QOS_FLOWID", "HAS_PQOS_FLOWID"]);
    for name in ["uplink_camera_windows.c", "uplink_camera_windows.h", "uplink_mic_ring.h"] {
        println!("cargo:rerun-if-changed={}", devices.join(name).display());
    }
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
        "stdc++", "vulkan-1", "gdi32", "user32", "dwmapi", "ws2_32", "winmm", "ole32", "oleaut32", "uuid", "mf", "mfplat", "mfreadwrite", "mfuuid", "d3d11", "dxgi",
    ];
    for name in system {
        println!("cargo:rustc-link-lib={name}");
    }
}

fn linux(client: &Path) {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let service = client.join("internal/service");
    let controller = client.join("internal/gui/controller");
    let devices = client.join("internal/platform");
    fs::write(out.join("session_preamble.h"), extract_preamble(&service.join("moonlight_cgo_linux.go"))).unwrap();

    let mut config = pkg_config::Config::new();
    config.cargo_metadata(false);
    // The distribution's, as for the Go client.
    let names = [
        "libavcodec", "libswscale", "libavutil", "opus", "openssl", "libpulse-simple", "libva", "libva-drm", "vulkan", "x11", "xext", "wayland-client", "wayland-egl", "egl", "gl",
    ];
    let libraries: Vec<_> = names.iter().map(|name| config.probe(name).unwrap_or_else(|e| panic!("{e}"))).collect();
    let mut includes: Vec<_> = libraries.iter().flat_map(|l| l.include_paths.clone()).collect();
    includes.sort();
    includes.dedup();

    let pyrowave = client.join("third_party/pyrowave");
    let archive = pyrowave.join("build/libusbridge-pyrowave.a");
    assert!(archive.exists(), "{} is missing: run client/scripts/build_pyrowave.sh", archive.display());
    println!("cargo:rerun-if-changed={}", archive.display());

    let sources = [
        "vk_video_impl_linux.c",
        "vk_video_wl_linux.c",
        "gl_video_impl_linux.c",
        "pyrowave_decode_linux.c",
        "phase_probe_linux.c",
        "presentation_time_protocol_linux.c",
        "phase_report.c",
        "bench_frames.c",
        "audio_level.c",
    ];
    cc::Build::new()
        .file("native/session_linux.c")
        .file("native/keys_wayland_linux.c")
        .file("native/wl-shortcuts-inhibit-protocol.c")
        .files(sources.map(|name| service.join(name)))
        .files(["mouse_capture_linux.c", "mouse_capture_wl_linux.c"].map(|name| controller.join(name)))
        .file(devices.join("uplink_camera_linux.c"))
        .include(&out)
        .include(&service)
        .include(client.join("moonlight-common-c/src"))
        .include(client.join("moonlight-common-c/enet/include"))
        .include(pyrowave.join("vendor/pyrowave"))
        .includes(&includes)
        // As cgo builds them.
        .define("_GNU_SOURCE", None)
        .opt_level(2)
        .warnings(false)
        .compile("usbridge-stream-native");
    moonlight(&client.join("moonlight-common-c"), &includes, &[]);
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed={}", service.display());
    for name in ["uplink_camera_linux.c", "uplink_camera_linux.h"] {
        println!("cargo:rerun-if-changed={}", devices.join(name).display());
    }
    println!("cargo:rerun-if-changed={}", controller.join("mouse_capture_linux.c").display());
    println!("cargo:rerun-if-changed={}", controller.join("mouse_capture_wl_linux.c").display());

    println!("cargo:rustc-link-search=native={}", pyrowave.join("build").display());
    println!("cargo:rustc-link-lib=static=usbridge-pyrowave");
    for library in &libraries {
        for path in &library.link_paths {
            println!("cargo:rustc-link-search=native={}", path.display());
        }
        for name in &library.libs {
            println!("cargo:rustc-link-lib={name}");
        }
    }
    for name in ["stdc++", "m", "dl", "pthread"] {
        println!("cargo:rustc-link-lib={name}");
    }
}

fn android(client: &Path) {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let service = client.join("internal/service");
    fs::write(out.join("session_preamble.h"), extract_preamble(&service.join("moonlight_cgo_android.go"))).unwrap();

    // OpenSSL and Opus come from client/scripts/build_moonlight.sh.
    let folder = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "android",
        "arm" => "android-armeabi-v7a",
        other => panic!("no libraries for Android on {other}"),
    };
    let built = client.join("moonlight-common-c/build").join(folder);
    assert!(built.join("libssl.a").exists(), "{} has no libraries: run client/scripts/build_moonlight.sh for Android", built.display());
    let includes = [built.join("openssl/include"), built.join("opus/include/opus")];

    let sources = [
        "vk_video_impl_android.c",
        "gl_video_impl_android.c",
        "gles_overlay_android.c",
        "net_graph_stats_android.c",
        "phase_vsync_android.c",
        "video_latency_android.c",
        "video_sps_android.c",
        "phase_report.c",
        "bench_frames.c",
        "audio_level.c",
        "h264_nal.c",
        "h264_sei.c",
        "h264_stream.c",
    ];
    cc::Build::new()
        .file("native/session_android.c")
        .files(sources.map(|name| service.join(name)))
        .include(&out)
        .include(&service)
        .include(client.join("moonlight-common-c/src"))
        .include(client.join("moonlight-common-c/enet/include"))
        .includes(&includes)
        .define("__ANDROID_UNAVAILABLE_SYMBOLS_ARE_WEAK__", None)
        // Only names Rust exports are visible to Java; see video/android.rs.
        .define("Java_io_usbridge_client_PhaseBridge_onVsync", "us_on_vsync")
        .opt_level(2)
        .warnings(false)
        .compile("usbridge-stream-native");
    moonlight(&client.join("moonlight-common-c"), &includes, &[]);
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed={}", service.display());

    for path in [built.clone(), built.join("opus/lib")] {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    for name in ["static=ssl", "static=crypto", "static=opus", "mediandk", "aaudio", "vulkan", "android", "EGL", "GLESv3", "log", "m", "dl"] {
        println!("cargo:rustc-link-lib={name}");
    }
}

fn macos(client: &Path) {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let service = client.join("internal/service");
    fs::write(out.join("session_preamble.h"), extract_preamble(&service.join("moonlight_cgo_apple.go"))).unwrap();

    let devices = client.join("internal/platform");
    for name in ["uplink_camera_darwin.m", "uplink_camera_darwin.h"] {
        println!("cargo:rerun-if-changed={}", devices.join(name).display());
    }

    // Homebrew's, as for the Go client.
    let mut config = pkg_config::Config::new();
    config.cargo_metadata(false);
    let libraries: Vec<_> = ["opus", "openssl"].iter().map(|name| config.probe(name).unwrap_or_else(|e| panic!("{e}"))).collect();
    let includes: Vec<_> = libraries.iter().flat_map(|l| l.include_paths.clone()).collect();

    // client/scripts/build_pyrowave_macos.sh builds it.
    let pyrowave = client.join("third_party/pyrowave");
    assert!(
        pyrowave.join("build/libusbridge-pyrowave.a").exists(),
        "{} has no PyroWave: run client/scripts/build_pyrowave_macos.sh",
        pyrowave.join("build").display()
    );

    let sources = ["metal_video_impl_darwin.m", "pyrowave_decode_darwin.m", "phase_report.c", "bench_frames.c", "audio_level.c", "h264_nal.c", "h264_sei.c", "h264_stream.c"];
    cc::Build::new()
        .file("native/session_macos.m")
        .file("native/video_macos.m")
        .files(sources.map(|name| service.join(name)))
        .file(client.join("internal/gui/controller/mouse_capture_darwin.m"))
        .file(devices.join("uplink_camera_darwin.m"))
        .include(&out)
        .include(&service)
        .include(client.join("moonlight-common-c/src"))
        .include(client.join("moonlight-common-c/enet/include"))
        .include(pyrowave.join("metal"))
        .includes(&includes)
        // cgo builds the whole package so; the Go code relies on it.
        .flag("-fobjc-arc")
        .flag("-mmacosx-version-min=11.0")
        .opt_level(2)
        .warnings(false)
        .compile("usbridge-stream-native");
    moonlight(&client.join("moonlight-common-c"), &includes, &[]);
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed={}", service.display());

    println!("cargo:rustc-link-search=native={}", pyrowave.join("build").display());
    println!("cargo:rustc-link-lib=static=usbridge-pyrowave");
    for library in &libraries {
        for path in &library.link_paths {
            println!("cargo:rustc-link-search=native={}", path.display());
        }
        for name in &library.libs {
            println!("cargo:rustc-link-lib={name}");
        }
    }
    println!("cargo:rustc-link-lib=c++");
    let frameworks = [
        "AppKit", "AVFoundation", "AudioToolbox", "CoreAudio", "CoreFoundation", "CoreMedia", "CoreVideo", "IOSurface", "Metal", "QuartzCore", "VideoToolbox",
    ];
    for name in frameworks {
        println!("cargo:rustc-link-lib=framework={name}");
    }
}

/// With the OpenSSL and Opus of client-rs/ios/build_deps.sh; PyroWave and
/// FFmpeg are not used, VideoToolbox decodes.
fn ios(client: &Path) {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let service = client.join("internal/service");
    fs::write(out.join("session_preamble.h"), extract_preamble(&service.join("moonlight_cgo_apple.go"))).unwrap();

    let simulator = env::var("TARGET").unwrap().ends_with("-sim");
    let built = client.join("moonlight-common-c/build").join(if simulator { "ios-sim" } else { "ios" });
    assert!(built.join("openssl/lib/libssl.a").exists(), "{} has no libraries: run client-rs/ios/build_deps.sh", built.display());
    let includes = [built.join("openssl/include"), built.join("opus/include/opus")];

    let sources = ["phase_report.c", "bench_frames.c", "audio_level.c", "h264_nal.c", "h264_sei.c", "h264_stream.c"];
    cc::Build::new()
        .file("native/session_macos.m")
        .file("native/video_ios.m")
        .files(sources.map(|name| service.join(name)))
        .include(&out)
        .include(&service)
        .include(client.join("moonlight-common-c/src"))
        .include(client.join("moonlight-common-c/enet/include"))
        .includes(&includes)
        .flag("-fobjc-arc")
        .opt_level(2)
        .warnings(false)
        .compile("usbridge-stream-native");
    moonlight(&client.join("moonlight-common-c"), &includes, &[]);
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed={}", service.display());

    println!("cargo:rustc-link-search=native={}", built.join("openssl/lib").display());
    println!("cargo:rustc-link-search=native={}", built.join("opus/lib").display());
    for name in ["static=ssl", "static=crypto", "static=opus"] {
        println!("cargo:rustc-link-lib={name}");
    }
    let frameworks = ["UIKit", "AVFoundation", "AudioToolbox", "CoreAudio", "CoreFoundation", "CoreGraphics", "CoreMedia", "CoreVideo", "IOSurface", "Metal", "QuartzCore", "VideoToolbox"];
    for name in frameworks {
        println!("cargo:rustc-link-lib=framework={name}");
    }
}
