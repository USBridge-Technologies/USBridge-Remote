//! The keyboard, the cursors, and keeping the machine awake.

use serde::{Deserialize, Serialize};

/// How keys pressed here reach the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyboardMode {
    /// As keys: the machine's layout decides what they write.
    #[default]
    Keys,
    /// As the characters they write here, whatever the machine's layout is.
    Characters,
    /// The same, and the machine pastes them instead of typing.
    Clipboard,
}

/// Whose mouse cursors are seen over the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursors {
    Local,
    Remote,
    Both,
}

impl Cursors {
    /// Whether this computer's is shown, and whether the machine's is. A
    /// captured mouse has no place here, so only the machine's can tell where
    /// it is. A KVM's picture always has one.
    pub fn shown(self, kvm: bool, captured: bool) -> (bool, bool) {
        if captured { (false, true) } else { (self != Self::Remote, kvm || self != Self::Local) }
    }

    /// The one after it, of those that look different.
    pub fn next(self, kvm: bool) -> Self {
        match self {
            Self::Local if kvm => Self::Remote,
            Self::Local => Self::Both,
            Self::Both => Self::Remote,
            Self::Remote if kvm => Self::Both,
            Self::Remote => Self::Local,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Nudge {
    #[default]
    Mouse,
    Shift,
}

/// Does something small on the machine after a while without input, so it
/// neither sleeps nor locks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KeepAlive {
    pub nudge: Nudge,
    /// 0 is off.
    pub idle_seconds: u32,
}
