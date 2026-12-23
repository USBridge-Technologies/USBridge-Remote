//! Every text of the window is there in every language, and no other.

use std::{collections::{BTreeMap, BTreeSet}, fs, path::{Path, PathBuf}};

use regex::Regex;

fn files(folder: &Path, kind: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
        if path.is_dir() {
            found.extend(files(&path, kind));
        } else if path.extension().is_some_and(|e| e == kind) {
            found.push(path);
        }
    }
    found
}

#[test]
fn every_text_is_translated() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let kit = here.join("../../../client-rs/crates/app/ui/kit");
    let said = Regex::new(r#"(?:@tr\(|\btr!\(|\btext!\()\s*"((?:[^"\\]|\\.)*)""#).unwrap();
    let mut texts = BTreeSet::new();
    for file in [files(&here.join("ui"), "slint"), files(&kit, "slint"), files(&here.join("src"), "rs")].concat() {
        texts.extend(said.captures_iter(&fs::read_to_string(file).unwrap()).map(|c| c[1].to_owned()));
    }
    assert!(texts.len() > 300, "only {}", texts.len());
    let line = Regex::new(r#"(?m)^msgid "(.+)"\r?\nmsgstr "(.*)"\r?$"#).unwrap();
    for language in ["es", "uk"] {
        let file = fs::read_to_string(here.join("lang").join(language).join("LC_MESSAGES/usbridge-agent.po")).unwrap();
        let known: BTreeMap<_, _> = line.captures_iter(&file).map(|c| (c[1].to_owned(), c[2].to_owned())).collect();
        let missing: Vec<_> = texts.iter().filter(|t| !known.contains_key(*t)).collect();
        let unused: Vec<_> = known.keys().filter(|t| !texts.contains(*t)).collect();
        assert!(missing.is_empty() && unused.is_empty(), "{language}: missing {missing:#?}, unused {unused:#?}");
        for (text, own) in known {
            assert!(!own.is_empty() && text.matches("{}").count() == own.matches("{}").count(), "{language}: {text:?} and {own:?}");
        }
    }
}
