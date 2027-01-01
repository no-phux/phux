//! The words of the agent record, `phux.agent/v1` (ADR-0040/0046).
//!
//! `state` and `attention` are open: a newer word reads as `unknown` or
//! `normal`, and never fails the record.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The lifecycle word a record declares (OPEN enum: an unrecognized word
/// decodes to [`AgentState::Unknown`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "String")]
pub enum AgentState {
    /// No state declared, or an unrecognized (newer) vocabulary value.
    #[default]
    Unknown,
    /// Declared `idle`: available and not actively working.
    Idle,
    /// Declared `working`: actively doing work.
    Working,
    /// Declared `blocked`: waiting on human input or otherwise blocked.
    Blocked,
    /// Declared `done`: finished its task.
    Done,
}

impl AgentState {
    /// The vocabulary word for `word`, or `None` when this build does not
    /// recognize it. `"unknown"` is a recognized word.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "unknown" => Self::Unknown,
            "idle" => Self::Idle,
            "working" => Self::Working,
            "blocked" => Self::Blocked,
            "done" => Self::Done,
            _ => return None,
        })
    }

    /// The kebab-case wire/display word for this state.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
        }
    }

    /// The conventional attention for an undeclared `attention`:
    /// `blocked` is high, `working` normal, `done`/`unknown` low, `idle` none.
    #[must_use]
    pub const fn default_attention(self) -> AgentAttention {
        match self {
            Self::Blocked => AgentAttention::High,
            Self::Working => AgentAttention::Normal,
            Self::Done | Self::Unknown => AgentAttention::Low,
            Self::Idle => AgentAttention::None,
        }
    }
}

impl From<String> for AgentState {
    /// OPEN-enum decode: any string not in the v1 vocabulary is `Unknown`.
    fn from(word: String) -> Self {
        Self::from_word(&word).unwrap_or_default()
    }
}

impl fmt::Display for AgentState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How loudly a record asks to be noticed (OPEN enum: an unrecognized word
/// decodes to [`AgentAttention::Normal`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", from = "String")]
pub enum AgentAttention {
    /// Declared `none`, or derived from `idle`.
    None,
    /// Declared `low`, or derived from a finished or undeclared state.
    Low,
    /// Declared `normal`, an unrecognized word, or derived from `working`.
    #[default]
    Normal,
    /// Declared `high`, or derived from `blocked`.
    High,
}

impl AgentAttention {
    /// The attention level for `word`, or `None` when this build does not
    /// recognize it.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "none" => Self::None,
            "low" => Self::Low,
            "normal" => Self::Normal,
            "high" => Self::High,
            _ => return None,
        })
    }

    /// The kebab-case wire/display word for this attention level.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }
}

impl From<String> for AgentAttention {
    /// OPEN-enum decode: any string not in the v1 vocabulary is `Normal`.
    fn from(word: String) -> Self {
        Self::from_word(&word).unwrap_or_default()
    }
}

impl fmt::Display for AgentAttention {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub use phux_protocol::wire::frame::MAX_AGENT_RECORD_BYTES;

#[cfg(test)]
mod tests {
    use super::{AgentAttention, AgentState};

    /// The serialized words are the `phux.agent/v1` vocabulary, and decode is
    /// open: a word this build does not know is the default, never an error.
    #[test]
    fn the_vocabulary_round_trips_through_its_words() {
        for state in [
            AgentState::Unknown,
            AgentState::Idle,
            AgentState::Working,
            AgentState::Blocked,
            AgentState::Done,
        ] {
            let word = serde_json::to_string(&state).expect("serialize");
            assert_eq!(word, format!("\"{state}\""));
            assert_eq!(serde_json::from_str::<AgentState>(&word).ok(), Some(state));
        }
        for attention in [
            AgentAttention::None,
            AgentAttention::Low,
            AgentAttention::Normal,
            AgentAttention::High,
        ] {
            let word = serde_json::to_string(&attention).expect("serialize");
            assert_eq!(word, format!("\"{}\"", attention.as_str()));
            assert_eq!(
                serde_json::from_str::<AgentAttention>(&word).ok(),
                Some(attention)
            );
        }
        assert_eq!(
            serde_json::from_str::<AgentState>(r#""hibernating""#).ok(),
            Some(AgentState::Unknown)
        );
        assert_eq!(
            serde_json::from_str::<AgentAttention>(r#""maximal""#).ok(),
            Some(AgentAttention::Normal)
        );
    }
}
