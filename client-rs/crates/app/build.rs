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
}
