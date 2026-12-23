//! Linux: PulseAudio, or PipeWire that acts like it.

use std::{io, process::Command};

use serde::Deserialize;

use super::{Output, Sound};

#[derive(Default)]
pub struct System {}

fn ask(args: &[&str]) -> io::Result<Vec<u8>> {
    let answer = Command::new("pactl").args(args).output()?;
    if answer.status.success() { Ok(answer.stdout) } else { Err(io::Error::other(String::from_utf8_lossy(&answer.stderr).trim().to_owned())) }
}

fn parse(json: &[u8]) -> io::Result<Vec<Output>> {
    #[derive(Deserialize)]
    struct Sink {
        name: String,
        #[serde(default)]
        description: String,
    }
    let sinks: Vec<Sink> = serde_json::from_slice(json)?;
    Ok(sinks.into_iter().map(|s| Output { name: if s.description.is_empty() { s.name.clone() } else { s.description }, id: s.name }).collect())
}

impl Sound for System {
    fn outputs(&self) -> io::Result<Vec<Output>> {
        parse(&ask(&["-f", "json", "list", "sinks"])?)
    }

    fn main(&self) -> io::Result<String> {
        Ok(String::from_utf8_lossy(&ask(&["get-default-sink"])?).trim().to_owned())
    }

    /// Streamers here take the sound from any output, so none has to change.
    fn set_main(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_pactl_says() {
        let found = parse(br#"[{"index":1,"name":"alsa_output.pci","description":"Speakers"},{"name":"null"}]"#).unwrap();
        assert_eq!(found, [Output { id: "alsa_output.pci".into(), name: "Speakers".into() }, Output { id: "null".into(), name: "null".into() }]);
    }
}
