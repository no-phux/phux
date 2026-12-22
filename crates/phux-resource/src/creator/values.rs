//! The small values both sides of the contract share.

use std::path::PathBuf;

use phux_core::block::{Attribution, CreatorName, Evidence, Opaque, Party};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// What a flavor's size is measured in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeUnit {
    /// It has no size to set.
    #[default]
    None,
    /// Character cells.
    Cells,
    /// Pixels.
    Pixels,
}

/// A size, in the unit the flavor declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Size {
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
    /// What both count.
    pub unit: SizeUnit,
    /// One cell in pixels, when the viewer knows it.
    #[serde(default)]
    pub cell: Option<(u16, u16)>,
}

/// What a block is doing, in the few words every list can show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nothing is doing anything.
    Idle,
    /// Busy.
    Working,
    /// Waiting for someone.
    NeedsYou,
    /// Finished what it was asked.
    Done,
    /// Not known, or a word a newer creator uses.
    #[default]
    #[serde(other)]
    Unknown,
}

/// How far along something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Progress {
    /// Parts done.
    pub done: u32,
    /// Of how many, when known.
    #[serde(default)]
    pub total: Option<u32>,
}

/// Most bytes in [`Status::title`] and in [`Status::note`].
pub const MAX_STATUS_TEXT_BYTES: usize = 256;

/// The small common set every list can show. The newest replaces the last
/// whole: what is left out is no longer so.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// What it calls itself now.
    pub title: Option<String>,
    /// What it is doing.
    pub activity: Activity,
    /// Where it works.
    #[serde(with = "super::text::directory")]
    pub directory: Option<PathBuf>,
    /// How far along it is.
    pub progress: Option<Progress>,
    /// One plain line.
    pub note: Option<String>,
}

impl Status {
    /// Why core would refuse this status.
    ///
    /// # Errors
    ///
    /// [`Refused`] for text that is too long or is not one plain line.
    pub fn check(&self) -> Result<(), Refused> {
        let texts = [("title", &self.title), ("note", &self.note)];
        for (name, text) in texts {
            let Some(text) = text else { continue };
            if text.len() > MAX_STATUS_TEXT_BYTES || text.chars().any(char::is_control) {
                return Err(Refused::new(format!(
                    "{name} is not one line of at most {MAX_STATUS_TEXT_BYTES} bytes"
                )));
            }
        }
        Ok(())
    }
}

/// How to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// Ask it to, and do no more than that. Core follows with [`Self::Now`]
    /// if it was told to force it.
    Ask {
        /// How long it has.
        within_ms: u32,
    },
    /// End it whatever it is doing.
    Now,
}

/// Facts about where a block was opened. All of them are optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartHints {
    /// The directory of the block it was opened from.
    #[serde(with = "super::text::directory")]
    pub directory: Option<PathBuf>,
    /// The default colors of whoever opened it.
    #[serde(with = "super::text::opaque_or_none")]
    pub colors: Option<Opaque>,
}

/// What a person must see before saved options run again. Never the values
/// of environment variables.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartSummary {
    /// The exact program and its arguments.
    pub argv: Vec<String>,
    /// Where it runs.
    #[serde(default, with = "super::text::directory")]
    pub directory: Option<PathBuf>,
    /// The names of the environment variables it gets.
    #[serde(default)]
    pub env_names: Vec<String>,
}

/// Someone a creator names. It carries no evidence, because a creator can't
/// give any: core marks whatever it says as [`Evidence::Vouched`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Claim {
    /// Who.
    pub party: Party,
    /// Their name as people know it.
    #[serde(default)]
    pub label: Option<String>,
}

impl Claim {
    /// This claim as core records it, vouched for by `by`.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it names someone only another creator can name.
    pub fn vouched(self, by: &CreatorName) -> Result<Attribution, Refused> {
        if let Party::Outside { creator, .. } = &self.party
            && creator != by
        {
            return Err(Refused::new(format!(
                "{by} can't name someone at {creator}"
            )));
        }
        Ok(Attribution {
            party: self.party.into(),
            evidence: Evidence::Vouched { by: by.clone() }.into(),
            label: self.label,
        })
    }
}

/// Refused before anything happened. Doing it again is safe and pointless.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[error("{why}")]
pub struct Refused {
    /// Why, for the person who asked.
    pub why: String,
}

impl Refused {
    /// Refused because of `why`.
    pub fn new(why: impl Into<String>) -> Self {
        Self { why: why.into() }
    }
}
