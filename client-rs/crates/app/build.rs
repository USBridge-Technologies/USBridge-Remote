fn main() {
    let debug = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    let config = slint_build::CompilerConfiguration::new()
        // The only stock widgets used are scroll views; dark matches ours.
        .with_style("fluent-dark".into())
        // The click tests find controls through it.
        .with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config).expect("the UI compiles");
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
        println!("cargo:rerun-if-changed=native/ios.m");
        cc::Build::new().file("native/ios.m").flag("-fobjc-arc").opt_level(2).compile("usbridge-app-ios");
        println!("cargo:rustc-link-lib=framework=UIKit");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
