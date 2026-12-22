//! What is true of a block now and is not stored: its status, who sizes it
//! and who may type into it.

use bytes::BytesMut;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Size {
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
    /// In what.
    pub unit: SizeUnit,
    /// One cell's width and height in pixels, when known.
    pub cell: Option<(u16, u16)>,
}

impl Value for Size {
    const TYPE: &'static str = "size";

    fn put(&self, id: u32, out: &mut BytesMut) -> Result<(), Fault> {
        let (cell_width, cell_height) = self.cell.unwrap_or_default();
        let mut bytes = [0; 13];
        bytes[..4].copy_from_slice(&self.width.to_be_bytes());
        bytes[4..8].copy_from_slice(&self.height.to_be_bytes());
        bytes[8] = match self.unit {
            SizeUnit::None => 0,
            SizeUnit::Cells => 1,
            SizeUnit::Pixels => 2,
        };
        bytes[9..11].copy_from_slice(&cell_width.to_be_bytes());
        bytes[11..].copy_from_slice(&cell_height.to_be_bytes());
        Encoder::new(out).write_field(id, &bytes);
        Ok(())
    }

    fn take(span: Span<'_>) -> Result<Self, Fault> {
        let bytes: [u8; 13] = span.exact()?;
        let (pairs, _) = bytes[9..].as_chunks::<2>();
        let (words, _) = bytes.as_chunks::<4>();
        let &[cell_width, cell_height] = pairs else {
            return Err(span.damaged("it is not a size"));
        };
        let cell = (
            u16::from_be_bytes(cell_width),
            u16::from_be_bytes(cell_height),
        );
        Ok(Self {
            width: u32::from_be_bytes(words[0]),
            height: u32::from_be_bytes(words[1]),
            unit: match bytes[8] {
                0 => SizeUnit::None,
                1 => SizeUnit::Cells,
                2 => SizeUnit::Pixels,
                other => return Err(Fault::unknown("size unit", other)),
            },
            cell: (cell != (0, 0)).then_some(cell),
        })
    }
}

/// A connected client. The number is only good while it is connected.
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
