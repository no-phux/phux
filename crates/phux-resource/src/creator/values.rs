//! The small values both sides of the contract share.

use std::path::PathBuf;

use phux_core::block::{Attribution, Claim, CreatorName, Evidence, Opaque, Party};
use phux_core::escape_command;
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
    /// How dense the viewer's display is, in percent of one pixel for each
    /// point, for a size in pixels: 200 when two make one point. Absent: 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<u16>,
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

/// Most bytes in [`Claim::label`].
pub const MAX_LABEL_BYTES: usize = 256;

/// Most bytes in a directory a creator names.
pub const MAX_DIRECTORY_BYTES: usize = 4096;

/// Most bytes in each text of a [`Status`].
pub const MAX_STATUS_TEXT_BYTES: usize = 256;

/// Most bytes in [`Status::detail`], written as text.
pub const MAX_DETAIL_BYTES: usize = 4096;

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
    /// More about it, in words of the creator's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// `text` as the one plain line that a [`Status`] takes, or nothing if that is
/// empty.
#[must_use]
pub fn status_line(text: &str) -> Option<String> {
    let mut line: String = text.chars().filter(|c| !c.is_control()).collect();
    line.truncate(line.floor_char_boundary(MAX_STATUS_TEXT_BYTES));
    (!line.is_empty()).then_some(line)
}

impl StartSummary {
    /// It also sets these. The owner reads the values too, as one like `PATH`
    /// or `LD_PRELOAD` can run something else.
    #[must_use]
    pub fn sets(mut self, env: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut lines: Vec<_> = self.whole.take().into_iter().collect();
        for (name, value) in env {
            let one = escape_command(&[format!("{name}={value}")]);
            lines.push(format!("sets {one}"));
            self.env_names.push(name);
        }
        self.whole = (!lines.is_empty()).then(|| lines.join("\n"));
        self
    }
}

impl Status {
    /// Why core would refuse this status.
    ///
    /// # Errors
    ///
    /// [`Refused`] for text that is too long or is not one plain line.
    pub fn check(&self) -> Result<(), Refused> {
        for (name, text) in [("title", &self.title), ("note", &self.note)] {
            let Some(text) = text else { continue };
            if text.len() > MAX_STATUS_TEXT_BYTES || text.chars().any(char::is_control) {
                return Err(Refused::new(format!(
                    "{name} is not one line of at most {MAX_STATUS_TEXT_BYTES} bytes"
                )));
            }
        }
        let directory = self.directory.as_ref();
        if directory.is_some_and(|path| path.as_os_str().len() > MAX_DIRECTORY_BYTES) {
            return Err(Refused::new("the directory is too long"));
        }
        let detail = self.detail.as_ref().map(ToString::to_string);
        if detail.is_some_and(|text| text.len() > MAX_DETAIL_BYTES) {
            let why = format!("its detail is over {MAX_DETAIL_BYTES} bytes");
            return Err(Refused::new(why));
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
    /// Whether this run begins as the block was made, so that it shows nothing
    /// of the runs before it. Only creators built into the server are told.
    #[serde(skip)]
    pub as_made: bool,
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
    /// What else they should know first, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The rest of what they should read, for the owner alone: what `note`
    /// leaves out, what the environment is set to. A line for each thing, with
    /// nothing in it that could look like the next one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
}

/// `claim` as core records it, vouched for by the creator `by`. A creator
/// gives no evidence, because it can't: this is all its word is worth.
///
/// # Errors
///
/// [`Refused`] when it names someone only another creator can name, or its
/// label is too long.
pub fn vouched(claim: Claim, by: &CreatorName) -> Result<Attribution, Refused> {
    if let Party::Outside { creator, .. } = &claim.party
        && creator != by
    {
        return Err(Refused::new(format!(
            "{by} can't name someone at {creator}"
        )));
    }
    let label = claim.label;
    if label
        .as_ref()
        .is_some_and(|label| label.len() > MAX_LABEL_BYTES)
    {
        return Err(Refused::new("the label is too long"));
    }
    Ok(Attribution {
        party: claim.party.into(),
        evidence: Evidence::Vouched { by: by.clone() }.into(),
        label,
    })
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
