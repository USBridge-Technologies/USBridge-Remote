//! Puts the web client into the agent. `USBRIDGE_WEB_CLIENT` is the folder
//! with its files; without it the agent has none and says so.

use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    println!("cargo::rerun-if-env-changed=USBRIDGE_WEB_CLIENT");
    let mut list = String::from("&[\n");
    if let Some(folder) = env::var_os("USBRIDGE_WEB_CLIENT").map(PathBuf::from) {
        println!("cargo::rerun-if-changed={}", folder.display());
        let mut files: Vec<PathBuf> = fs::read_dir(&folder).expect("USBRIDGE_WEB_CLIENT is a folder").map(|f| f.expect("it can be read").path()).filter(|f| f.is_file()).collect();
        files.sort();
        assert!(files.iter().any(|f| f.ends_with("index.html")), "there is no web client in {}", folder.display());
        for file in files.iter().filter(|f| !f.ends_with("README.md")) {
            println!("cargo::rerun-if-changed={}", file.display());
            let file = fs::canonicalize(file).expect("it is there");
            let name = file.file_name().expect("a file has a name").to_string_lossy();
            writeln!(list, "    ({name:?}, include_bytes!({:?})),", file.display().to_string()).expect("writing to memory");
        }
    }
    list.push(']');
    fs::write(PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it")).join("web_client.rs"), list).expect("the output folder can be written to");
}
