fn main() {
    // Or a missing C file shows only when the phone loads the app.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-Wl,--no-undefined");
    }
}
