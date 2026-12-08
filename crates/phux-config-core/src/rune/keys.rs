//! `[rune.keys]`: chords and sequences, and the key modes beside them.

use serde::{Deserialize, Serialize};

/// `[rune.keys]`: chords and sequences, and the key modes beside them.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, schemars::JsonSchema)]
pub struct RuneKeys {
    /// `[rune.keys.modes.NAME]`: keys that act without their sequence
    /// while the mode is on. `"enter-mode:NAME"` turns a mode on;
    /// `"exit-mode"`, or Esc unless the mode binds it, turns it off.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub modes: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// A chord or `>`-joined sequence and the command it runs.
    #[serde(flatten)]
    pub chords: std::collections::BTreeMap<String, String>,
}

impl RuneKeys {
    /// Neither a binding nor a mode.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chords.is_empty() && self.modes.is_empty()
    }
}

impl std::ops::Deref for RuneKeys {
    type Target = std::collections::BTreeMap<String, String>;

    fn deref(&self) -> &Self::Target {
        &self.chords
    }
}

impl<const N: usize> From<[(String, String); N]> for RuneKeys {
    fn from(chords: [(String, String); N]) -> Self {
        Self {
            chords: chords.into(),
            modes: std::collections::BTreeMap::new(),
        }
    }
}
