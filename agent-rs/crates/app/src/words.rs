//! What the window says, in the language of its user. The texts in the code
//! are English; `lang` has the others, for the screens and for this code.
//! What the engine reports stays English, as in its log.

use std::{collections::HashMap, fmt::Display, io, sync::{LazyLock, atomic::{AtomicUsize, Ordering::Relaxed}}};

use crate::kept;

/// How they are called in the files, and by who speaks them.
pub const LANGUAGES: [(&str, &str); 3] = [("en", "English"), ("es", "Español"), ("uk", "Українська")];

static LANGUAGE: AtomicUsize = AtomicUsize::new(0);
static WORDS: LazyLock<[HashMap<String, String>; 2]> =
    LazyLock::new(|| [include_str!("../lang/es/LC_MESSAGES/usbridge-agent.po"), include_str!("../lang/uk/LC_MESSAGES/usbridge-agent.po")].map(read));

/// A text that `get` translates later.
macro_rules! text {
    ($text:literal) => {
        $text
    };
}

/// A text in the language of the user, with a value for each `{}`.
macro_rules! tr {
    ($text:literal) => {
        $crate::words::get($text)
    };
    ($text:literal, $($part:expr),+) => {
        $crate::words::fill($crate::words::get($text), &[$(&$part),+])
    };
}

pub(crate) use {text, tr};

/// The lines of a `.po` file, as this program writes them.
fn read(file: &str) -> HashMap<String, String> {
    let quoted = |line: &str| line.strip_prefix('"')?.strip_suffix('"').map(|t| t.replace("\\\"", "\"").replace("\\\\", "\\"));
    let lines: Vec<_> = file.lines().collect();
    lines.windows(2).filter_map(|pair| Some((quoted(pair[0].strip_prefix("msgid ")?)?, quoted(pair[1].strip_prefix("msgstr ")?)?))).filter(|(text, _)| !text.is_empty()).collect()
}

pub fn get(text: &'static str) -> &'static str {
    LANGUAGE.load(Relaxed).checked_sub(1).and_then(|i| WORDS[i].get(text)).map_or(text, String::as_str)
}

pub fn fill(text: &str, parts: &[&dyn Display]) -> String {
    let mut pieces = text.split("{}");
    let mut all = pieces.next().unwrap_or_default().to_owned();
    for (i, piece) in pieces.enumerate() {
        all += &parts.get(i).map(ToString::to_string).unwrap_or_default();
        all += piece;
    }
    all
}

/// Needs a window to be there already.
fn speak(language: usize) {
    LANGUAGE.store(language, Relaxed);
    // English is no translation.
    let _ = slint::select_bundled_translation(if language == 0 { "" } else { LANGUAGES[language].0 });
}

pub fn language() -> usize {
    LANGUAGE.load(Relaxed)
}

/// As chosen last time.
pub fn start() {
    let kept = kept::get("language");
    speak(LANGUAGES.iter().position(|(c, _)| kept == *c).unwrap_or(0));
}

pub fn choose(language: usize) -> io::Result<()> {
    let language = language.min(LANGUAGES.len() - 1);
    speak(language);
    kept::set("language", LANGUAGES[language].0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_where_they_belong() {
        assert_eq!(fill("{} of {} in use.", &[&1, &"2"]), "1 of 2 in use.");
        assert_eq!(fill("{} as {}", &[&"a{}", &"b"]), "a{} as b");
        assert_eq!(fill("nothing", &[]), "nothing");
        assert_eq!(read("msgid \"\"\nmsgstr \"\"\n\"Language: es\\n\"\n\nmsgid \"a \\\"b\\\"\"\nmsgstr \"c\"\n"), HashMap::from([("a \"b\"".into(), "c".into())]));
    }
}
