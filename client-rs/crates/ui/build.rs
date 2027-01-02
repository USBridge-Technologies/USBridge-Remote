fn main() {
    let debug = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    let config = slint_build::CompilerConfiguration::new()
        // The only stock widgets used are scroll views; dark matches ours.
        .with_style("fluent-dark".into())
        // The click tests find controls through it.
        .with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config).expect("the UI compiles");
}
