use std::{collections::HashMap, path::PathBuf};

fn main() {
    let debug = std::env::var("PROFILE").is_ok_and(|p| p == "debug");
    // The client's design system: both apps are made of the same parts.
    let kit = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../client-rs/crates/app/ui");
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_library_paths(HashMap::from([("usbridge".to_owned(), kit)]))
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        .with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config).expect("the UI compiles");
    // What Explorer shows for the program.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        println!("cargo:rerun-if-changed=../../../client-rs/crates/app/app-icon.ico");
        winresource::WindowsResource::new().set_icon("../../../client-rs/crates/app/app-icon.ico").compile().expect("the icon is added");
    }
}
