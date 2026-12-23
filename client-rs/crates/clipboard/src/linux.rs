//! Linux: by the programs people have for it. A Wayland desktop has two
//! clipboards, one of them for X11 programs.

use std::{env, hash::{DefaultHasher, Hash, Hasher}, io::{self, Read, Write}, path::PathBuf, process::{Command, Stdio}, thread::{self, sleep}, time::{Duration, Instant}};

use url::Url;

use super::{Clipboard, Raw};

const PATIENCE: Duration = Duration::from_secs(3);
const PNG: &str = "image/png";
const FILES: &str = "text/uri-list";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Wayland,
    Xclip,
    /// Knows only text.
    Xsel,
}

#[derive(Default)]
pub struct System {}

fn has(program: &str) -> bool {
    env::var_os("PATH").is_some_and(|path| env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// Looked for every time: the user may install one at any moment.
fn tools() -> Vec<Tool> {
    let mut tools = Vec::new();
    if env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty()) && has("wl-copy") && has("wl-paste") {
        tools.push(Tool::Wayland);
    }
    if has("xclip") {
        tools.push(Tool::Xclip);
    } else if tools.is_empty() && has("xsel") {
        tools.push(Tool::Xsel);
    }
    tools
}

/// What a program says, if all goes well and in time.
fn run(program: &str, args: &[&str], input: Option<&[u8]>) -> io::Result<Vec<u8>> {
    // Who writes leaves a copy of itself behind, which would hold the pipe.
    let (stdin, stdout) = if input.is_some() { (Stdio::piped(), Stdio::null()) } else { (Stdio::null(), Stdio::piped()) };
    let mut child = Command::new(program).args(args).stdin(stdin).stdout(stdout).stderr(Stdio::null()).spawn()?;
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        pipe.write_all(input)?;
    }
    let reader = child.stdout.take().map(|mut pipe| thread::spawn(move || {
        let mut output = Vec::new();
        pipe.read_to_end(&mut output).map(|_| output)
    }));
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > PATIENCE {
            child.kill()?;
            child.wait()?;
            return Err(io::ErrorKind::TimedOut.into());
        }
        sleep(Duration::from_millis(5));
    };
    let output = reader.map_or(Ok(Vec::new()), |r| r.join().unwrap_or_else(|_| Err(io::ErrorKind::Other.into())))?;
    if status.success() { Ok(output) } else { Err(io::Error::other(format!("{program}: {status}"))) }
}

impl Tool {
    /// The kinds of content there are now.
    fn kinds(self) -> String {
        let kinds = match self {
            Self::Wayland => run("wl-paste", &["--list-types"], None),
            Self::Xclip => run("xclip", &["-selection", "clipboard", "-o", "-t", "TARGETS"], None),
            Self::Xsel => return "text/plain".into(),
        };
        // They fail when it is empty.
        String::from_utf8_lossy(&kinds.unwrap_or_default()).into_owned()
    }

    fn get(self, kind: &str) -> Option<Vec<u8>> {
        let is_text = kind.is_empty();
        let data = match self {
            Self::Wayland if is_text => run("wl-paste", &["--no-newline"], None),
            Self::Wayland => run("wl-paste", &["--type", kind], None),
            Self::Xclip if is_text => run("xclip", &["-selection", "clipboard", "-o"], None),
            Self::Xclip => run("xclip", &["-selection", "clipboard", "-o", "-t", kind], None),
            Self::Xsel if is_text => run("xsel", &["--clipboard", "--output"], None),
            Self::Xsel => return None,
        };
        data.ok().filter(|d| !d.is_empty())
    }

    fn put(self, kind: &str, data: &[u8]) -> io::Result<()> {
        let is_text = kind.is_empty();
        let done = match self {
            Self::Wayland if is_text => run("wl-copy", &[], Some(data)),
            Self::Wayland => run("wl-copy", &["--type", kind], Some(data)),
            Self::Xclip if is_text => run("xclip", &["-selection", "clipboard"], Some(data)),
            Self::Xclip => run("xclip", &["-selection", "clipboard", "-t", kind], Some(data)),
            Self::Xsel if is_text => run("xsel", &["--clipboard", "--input"], Some(data)),
            Self::Xsel => return Err(io::Error::new(io::ErrorKind::Unsupported, "for pictures and files, install wl-clipboard or xclip")),
        };
        done.map(drop)
    }

    fn read(self) -> Option<Raw> {
        let kinds = self.kinds();
        let has = |kind: &str| kinds.lines().any(|k| k.trim() == kind);
        if has(FILES)
            && let Some(files) = self.get(FILES).map(|list| paths(&String::from_utf8_lossy(&list))).filter(|f| !f.is_empty())
        {
            return Some(Raw::Files(files));
        }
        if has(PNG)
            && let Some(png) = self.get(PNG)
        {
            return Some(Raw::Image(png));
        }
        // Without a kind for text, it would be the bytes of something else.
        let is_text = kinds.lines().any(|k| k.starts_with("text/") || ["UTF8_STRING", "STRING", "TEXT"].contains(&k.trim()));
        self.get("").filter(|_| is_text).and_then(|t| String::from_utf8(t).ok()).map(Raw::Text)
    }

    /// X11 knows since when it has been there. Otherwise the content itself
    /// must tell: a second text has the same kinds as the first.
    fn stamp(self, hash: &mut DefaultHasher) {
        match self {
            Self::Xclip if let Some(time) = self.get("TIMESTAMP") => time.hash(hash),
            _ => {
                let kinds = self.kinds();
                kinds.hash(hash);
                let kind = if kinds.contains(FILES) { FILES } else if kinds.contains(PNG) { PNG } else { "" };
                self.get(kind).hash(hash);
            }
        }
    }
}

fn paths(list: &str) -> Vec<PathBuf> {
    let lines = list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.filter_map(|line| Url::parse(line).ok().filter(|u| u.scheme() == "file")?.to_file_path().ok()).collect()
}

fn list(paths: &[PathBuf]) -> String {
    paths.iter().filter_map(|p| Url::from_file_path(p).ok()).map(|u| format!("{u}\r\n")).collect()
}

impl Clipboard for System {
    fn stamp(&mut self) -> io::Result<u64> {
        let mut hash = DefaultHasher::new();
        tools().into_iter().for_each(|tool| tool.stamp(&mut hash));
        Ok(hash.finish())
    }

    fn read(&mut self) -> io::Result<Option<Raw>> {
        Ok(tools().into_iter().find_map(Tool::read))
    }

    fn write(&mut self, what: &Raw) -> io::Result<()> {
        let list = if let Raw::Files(paths) = what { list(paths) } else { String::new() };
        let (kind, data) = match what {
            Raw::Text(text) => ("", text.as_bytes()),
            Raw::Image(png) => (PNG, &png[..]),
            Raw::Files(_) => (FILES, list.as_bytes()),
        };
        let nothing = io::Error::new(io::ErrorKind::Unsupported, "the clipboard needs wl-clipboard or xclip");
        // One of the two is enough.
        tools().into_iter().map(|tool| tool.put(kind, data)).reduce(Result::or).unwrap_or(Err(nothing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_addresses() {
        let files = [PathBuf::from("/home/a b/п.txt")];
        let text = list(&files);
        assert_eq!(text, "file:///home/a%20b/%D0%BF.txt\r\n");
        assert_eq!(paths(&format!("# comment\r\nhttps://example.com/x\r\n{text}")), files);
    }

    #[test]
    fn a_program_that_hangs_is_ended() {
        assert_eq!(run("cat", &[], Some(b"x")).unwrap(), b"");
        assert_eq!(run("echo", &["x"], None).unwrap(), b"x\n");
        assert_eq!(run("sleep", &["9"], None).unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
