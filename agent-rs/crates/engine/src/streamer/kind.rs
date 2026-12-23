//! The streamers the agent knows, and where their files are.

use std::{env, path::{Path, PathBuf}};

use crate::config::apart;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Usbridge,
    Sunshine,
    Vibepollo,
    Rubylight,
    Punktfunk,
}

/// Streamers of one family keep their pairings in the same file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Usbridge,
    Sunshine,
    Punktfunk,
}

const EXE: &str = env::consts::EXE_SUFFIX;

impl Kind {
    pub const ALL: [Self; 5] = [Self::Usbridge, Self::Sunshine, Self::Vibepollo, Self::Rubylight, Self::Punktfunk];

    /// The name in the settings and on the wire.
    pub fn id(self) -> &'static str {
        match self {
            Self::Usbridge => "rustshine",
            Self::Sunshine => "sunshine",
            Self::Vibepollo => "vibepollo",
            Self::Rubylight => "rubylight",
            Self::Punktfunk => "punktfunk",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Clients show it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Usbridge => "USBridge Streamer (Proprietary)",
            Self::Sunshine => "Sunshine (Open Source)",
            Self::Vibepollo => "Vibepollo (Open Source)",
            Self::Rubylight => "Rubylight (Open Source)",
            Self::Punktfunk => "Punktfunk (GameStream)",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Self::Usbridge => Family::Usbridge,
            Self::Punktfunk => Family::Punktfunk,
            _ => Family::Sunshine,
        }
    }

    /// The user name of its web page.
    pub fn login(self) -> &'static str {
        match self.family() {
            Family::Usbridge => "usbridge",
            Family::Sunshine => "sunshine",
            Family::Punktfunk => "",
        }
    }
}

/// The folders everything is found in.
#[derive(Debug, Clone)]
pub struct Places {
    /// The agent's data.
    pub state: PathBuf,
    /// Where the agent itself is installed.
    pub program: PathBuf,
    /// The user's settings of all programs.
    pub settings: PathBuf,
    /// The port where the USBridge Streamer talks to browsers.
    pub signalling: u16,
}

impl Places {
    pub fn new(state: &Path) -> Self {
        Self {
            state: state.to_owned(),
            program: env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default(),
            settings: apart().map_or_else(|| dirs::home_dir().unwrap_or_default().join(".config"), |folder| folder.join("settings")),
            signalling: if apart().is_some() { 8454 } else { 8444 },
        }
    }

    /// Where a downloaded streamer lives.
    pub fn downloaded(&self, kind: Kind) -> PathBuf {
        self.state.join(match kind {
            Kind::Usbridge => "usbridge-streamer",
            Kind::Sunshine => "sunshine-host",
            Kind::Vibepollo => "vibepollo-host",
            Kind::Rubylight => "rubylight-host",
            Kind::Punktfunk => "punktfunk",
        })
    }

    pub fn downloaded_program(&self, kind: Kind) -> PathBuf {
        let folder = self.downloaded(kind);
        match kind {
            Kind::Usbridge => folder.join(format!("usbridge-streamer{EXE}")),
            Kind::Sunshine if cfg!(target_os = "linux") => folder.join("usr/bin/sunshine"),
            Kind::Sunshine if cfg!(target_os = "macos") => folder.join("Sunshine.app/Contents/MacOS/Sunshine"),
            Kind::Vibepollo if cfg!(target_os = "linux") => folder.join("usr/bin/vibepollo"),
            Kind::Sunshine | Kind::Vibepollo => folder.join("sunshine.exe"),
            Kind::Rubylight => folder.join("butterpollo.exe"),
            Kind::Punktfunk => folder.join(format!("punktfunk-host{EXE}")),
        }
    }

    pub fn is_downloaded(&self, kind: Kind) -> bool {
        self.downloaded_program(kind).is_file()
    }

    /// The version beside a downloaded streamer.
    pub fn version(&self, kind: Kind) -> String {
        std::fs::read_to_string(self.downloaded(kind).join("VERSION")).unwrap_or_default().trim().to_owned()
    }

    /// The program to run: a downloaded one before one that came with the
    /// agent.
    pub fn program(&self, kind: Kind) -> Option<PathBuf> {
        let mut places = vec![self.downloaded_program(kind)];
        let with_agent = &self.program;
        match kind {
            Kind::Usbridge => {
                places.push(with_agent.join(format!("usbridge-streamer/usbridge-streamer{EXE}")));
                // Its folder and name before it was called that.
                for folder in [&self.state, with_agent] {
                    places.extend(["usbridge-streamer", "gamestream-server"].map(|name| folder.join(format!("rustshine/{name}{EXE}"))));
                }
            }
            Kind::Sunshine if cfg!(windows) => places.push(with_agent.join("sunshine/sunshine.exe")),
            Kind::Sunshine if cfg!(target_os = "macos") => places.push(with_agent.join("sunshine/Sunshine.app/Contents/MacOS/sunshine")),
            Kind::Sunshine => places.extend([with_agent.join("sunshine/usr/bin/sunshine"), with_agent.join("sunshine"), self.state.join("sunshine-runtime/usr/bin/sunshine")]),
            Kind::Punktfunk => places.push(with_agent.join(format!("punktfunk/punktfunk-host{EXE}"))),
            Kind::Vibepollo | Kind::Rubylight => {}
        }
        places.into_iter().find(|p| p.is_file())
    }

    /// Where its settings and pairings are.
    pub fn data(&self, family: Family) -> PathBuf {
        self.state.join(match family {
            Family::Usbridge => "rustshine",
            Family::Sunshine => "sunshine",
            Family::Punktfunk => "punktfunk",
        })
    }

    /// Its `key = value` settings.
    pub fn config(&self, kind: Kind) -> Option<PathBuf> {
        match kind.family() {
            Family::Usbridge if cfg!(windows) => Some(self.program.join("rustshine/config/sunshine.conf")),
            Family::Usbridge => Some(self.settings.join("rustshine/sunshine.conf")),
            family @ Family::Sunshine => Some(self.data(family).join("sunshine.conf")),
            Family::Punktfunk => None,
        }
    }

    pub fn log(&self) -> PathBuf {
        self.state.join("logs/sunshine-stdout.log")
    }

    pub fn apps(&self) -> PathBuf {
        self.state.join("apps.json")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_downloaded_streamer_comes_first() {
        let folder = tempfile::tempdir().unwrap();
        let places = Places { state: folder.path().join("state"), program: folder.path().join("program"), settings: folder.path().into(), signalling: 0 };
        assert_eq!(places.program(Kind::Usbridge), None);
        let put = |path: PathBuf| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            path
        };
        let old = put(places.state.join(format!("rustshine/gamestream-server{EXE}")));
        assert_eq!(places.program(Kind::Usbridge), Some(old));
        let new = put(places.downloaded_program(Kind::Usbridge));
        assert_eq!(places.program(Kind::Usbridge), Some(new));
        assert!(Kind::ALL.into_iter().all(|k| Kind::parse(k.id()) == Some(k)));
    }
}
