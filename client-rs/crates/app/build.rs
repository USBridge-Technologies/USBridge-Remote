/// The package's version with the number of commits as its third number, as
/// scripts/version.sh has it. Without git it stays as it is.
fn version() -> String {
    let package = std::env::var("CARGO_PKG_VERSION").unwrap();
    let git = |args: &[&str]| {
        let answer = std::process::Command::new("git").args(args).output().ok().filter(|a| a.status.success())?;
        Some(String::from_utf8(answer.stdout).ok()?.trim().to_owned())
    };
    // Grows with each commit, and with each change of the branch.
    if let Some(log) = git(&["rev-parse", "--git-path", "logs/HEAD"]).filter(|log| std::path::Path::new(log).exists()) {
        println!("cargo:rerun-if-changed={log}");
    }
    let Some(commits) = git(&["rev-list", "--count", "HEAD"]) else { return package };
    let (numbers, stage) = package.split_once('-').map_or((package.as_str(), ""), |(numbers, stage)| (numbers, stage));
    let (start, _) = numbers.rsplit_once('.').expect("three numbers");
    if stage.is_empty() { format!("{start}.{commits}") } else { format!("{start}.{commits}-{stage}") }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=USBRIDGE_VERSION={}", version());
    // What Explorer shows for the program.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        println!("cargo:rerun-if-changed=app-icon.ico");
        winresource::WindowsResource::new().set_icon("app-icon.ico").compile().expect("the icon is added");
    }
    // The camera of the Go client, for reading QR codes.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux") {
        let camera = "../../../client/internal/gui/controller/v4l2camera_impl_linux";
        println!("cargo:rerun-if-changed={camera}.c");
        println!("cargo:rerun-if-changed={camera}.h");
        cc::Build::new().file(format!("{camera}.c")).opt_level(2).compile("usbridge-app-camera");
    }
    // macOS ends a program that asks for the camera without saying what for. This
    // one is not in a bundle, so it carries the text itself.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rerun-if-changed=native/macos-info.plist");
        let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{folder}/native/macos-info.plist");
    }
    // What the app asks of UIKit: src/platform/ios.rs.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "ios") {
        let sources = ["native/ios.m", "native/ios_controls.m", "../../../client/internal/gui/controller/qr_scanner_impl_ios.m"];
        sources.iter().for_each(|source| println!("cargo:rerun-if-changed={source}"));
        cc::Build::new().files(sources).flag("-fobjc-arc").opt_level(2).compile("usbridge-app-ios");
        for framework in ["AVFoundation", "Foundation", "SafariServices", "UIKit"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
}
