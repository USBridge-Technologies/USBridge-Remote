fn main() {
    // Or a missing C file shows only when the phone loads the app.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-Wl,--no-undefined");
        println!("cargo:rerun-if-changed=native/libcpp.cpp");
        cc::Build::new().cpp(true).cpp_link_stdlib(None).file("native/libcpp.cpp").opt_level(2).compile("usbridge-android-libcpp");
    }
}
