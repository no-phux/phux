//! What is true of a block now and is not stored: its status, who sizes it
//! and who may type into it.

use bytes::BytesMut;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use super::fault::Fault;
use super::keys::Stamp;
use super::open::{Kept, Open};
use super::party::Attribution;
use super::value::{Span, Value};
use crate::wire::encode::Encoder;

/// The small common set every list can show.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Status {
    /// What it calls itself now.
    pub title: Option<String>,
    /// What it is doing.
    #[serde(default)]
    pub activity: Open<Activity>,
    /// The directory it is in.
    pub directory: Option<String>,
    /// How far along it is.
    pub progress: Option<Kept<Progress>>,
    /// One plain line, at most 256 bytes.
    pub note: Option<String>,
    /// The agent in it, when the block itself is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// What runs in it, when that is seen. Each text has at most 256 bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occupant: Option<Kept<Occupant>>,
}

/// What the server sees running in a terminal, in the words of the 1.x record
/// `phux.pane-occupant/v1`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one terminal"
)]
pub struct Occupant {
    /// The program in the foreground.
    pub foreground: String,
    /// That is the shell the terminal was started with.
    #[serde(default)]
    pub is_pane_shell: bool,
    /// More runs behind it.
    #[serde(default)]
    pub background: bool,
    /// It reads a password.
    #[serde(default)]
    pub password: bool,
    /// It reads whole lines, not keys.
    #[serde(default)]
    pub line_mode: bool,
    /// The icon it set.
    #[serde(default)]
    pub icon: Option<String>,
    /// The file name of the script that a shell or interpreter runs.
    #[serde(default)]
    pub script: Option<String>,
}

/// What a block is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// Nobody said.
    #[default]
    Unknown,
    /// Waiting for something to do.
    Idle,
    /// Working.
    Working,
    /// Waiting for a person.
    NeedsYou,
    /// Finished what it was asked.
    Done,
}

/// What happened in a block since a person last looked at it.
///
/// Each person has their own, the same on all of their devices: whatever is
/// enrolled as a person's device belongs to the owner, as the owner's local
/// clients do. Clients of agents and scripts have none, and never clear one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Unseen {
    /// The strongest thing that happened.
    pub what: Open<UnseenWhat>,
    /// When that happened last.
    pub since: Stamp,
}

/// What a person has not seen yet, weakest first. A weaker one never takes
/// the place of a stronger one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnseenWhat {
    /// It put something out.
    Output,
    /// It asked for attention.
    Bell,
    /// It finished what it was asked.
    Finished,
}

/// How far along something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Progress {
    /// Steps done.
    pub done: u32,
    /// Steps in all, when known.
    pub total: Option<u32>,
}

/// What a size counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SizeUnit {
    /// It has no size.
    #[default]
    None,
    /// Character cells.
    Cells,
    /// Pixels.
    Pixels,
}

/// How large a block is drawn.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Size {
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
    /// In what.
    pub unit: Open<SizeUnit>,
    /// One cell's width and height in pixels, when known.
    pub cell: Option<(u16, u16)>,
}

impl SizeUnit {
    const NAMES: [(Self, &'static str); 3] = [
        (Self::None, "none"),
        (Self::Cells, "cells"),
        (Self::Pixels, "pixels"),
    ];
}

/// Longest name of a unit, in bytes.
const MAX_UNIT_BYTES: usize = 32;

/// The unit is written as its name, so one this build does not know is
/// passed on like any other word.
impl Value for Size {
    const TYPE: &'static str = "size";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        let unit = match &self.unit {
            Open::Known(unit) => SizeUnit::NAMES.iter().find(|(known, _)| known == unit),
            Open::Unknown(_) => None,
        };
        let unit = match (unit, &self.unit) {
            (Some((_, name)), _) => name,
            (None, Open::Unknown(Json::String(name))) => name.as_str(),
            _ => return Err(Fault::damaged("a size", "its unit is not a word")),
        };
        if unit.is_empty() || unit.len() > MAX_UNIT_BYTES {
            return Err(Fault::Long("a size's unit"));
        }
        let (cell_width, cell_height) = self.cell.unwrap_or_default();
        let mut bytes = [0; 12 + MAX_UNIT_BYTES];
        bytes[..4].copy_from_slice(&self.width.to_be_bytes());
        bytes[4..8].copy_from_slice(&self.height.to_be_bytes());
        bytes[8..10].copy_from_slice(&cell_width.to_be_bytes());
        bytes[10..12].copy_from_slice(&cell_height.to_be_bytes());
        bytes[12..12 + unit.len()].copy_from_slice(unit.as_bytes());
        Encoder::new(out).write_field(id, &bytes[..12 + unit.len()]);
        Ok(())
    }

    fn take(mut span: Span<'_>) -> Result<Self, Fault> {
        let width = u32::from_be_bytes(span.cut_exact()?);
        let height = u32::from_be_bytes(span.cut_exact()?);
        let cell = (
            u16::from_be_bytes(span.cut_exact()?),
            u16::from_be_bytes(span.cut_exact()?),
        );
        let unit = span.text()?;
        if unit.is_empty() || unit.len() > MAX_UNIT_BYTES {
            return Err(span.damaged("its unit is 1 to 32 bytes"));
        }
        let known = SizeUnit::NAMES.iter().find(|(_, name)| *name == unit);
        Ok(Self {
            width,
            height,
            unit: known.map_or_else(
                || Open::Unknown(Json::String(unit.to_owned())),
                |(unit, _)| Open::Known(*unit),
            ),
            cell: (cell != (0, 0)).then_some(cell),
        })
    }
}

/// A connected client. The number is good while it is connected, or comes
/// back as the same one (`HELLO_OK.client`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ClientRef {
    /// Its number, which `HELLO_OK` told it.
    pub id: u32,
    /// The name it gave.
    pub name: String,
}

/// Who decides how large a block is drawn. One client does, and the others
/// that show it wait in line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SizeOwner {
    /// The size now. Kept when nobody is left.
    pub size: Kept<Size>,
    /// Whose size it is. Absent: nobody shows it.
    pub owner: Option<Kept<ClientRef>>,
    /// Whether typing elsewhere leaves the owner in place.
    pub pinned: bool,
    /// Who is next, in order.
    pub waiting: Vec<Kept<ClientRef>>,
}

/// The only client that may type into a block now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InputLease {
    /// That client.
    pub holder: Kept<ClientRef>,
    /// Who it types for.
    pub by: Kept<Attribution>,
    /// When it lapses unless taken again.
    pub until: Option<Stamp>,
}
