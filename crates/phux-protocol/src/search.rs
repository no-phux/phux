//! Text in all that resources still hold (`SEARCH`, `features_ext2.SEARCH`,
//! `docs/protocol.md#searching-what-panes-hold`).
//!
//! The server keeps nothing between two answers: a client that wants more
//! sends the query again with [`SearchPage::next`], and one that does not
//! has cancelled the search.

use serde::{Deserialize, Serialize};

use crate::ids::ResourceId;
use crate::wire::decode::Decoder;
use crate::wire::encode::Encoder;
use crate::wire::error::DecodeError;

/// Most resources one `SEARCH` names.
pub const MAX_SEARCH_PANES: usize = 1024;
/// Most bytes of the text a `SEARCH` looks for.
pub const MAX_SEARCH_TEXT: usize = 512;
/// Most hits in one answer; a larger [`SearchQuery::limit`] means this.
pub const MAX_SEARCH_HITS: u16 = 500;
/// Most bytes of a line in a [`SearchHit`].
pub const MAX_SEARCH_LINE: usize = 512;

/// What a `SEARCH` looks for, and where.
///
/// `P` is how a resource is named: by 1.x's handle, or by 2.0's
/// `BlockRef`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery<P = ResourceId> {
    /// What to look through, all on one server and in this order; at most
    /// [`MAX_SEARCH_PANES`]. Of any kind: see [`SearchPage::skipped`].
    #[serde(alias = "blocks")]
    pub panes: Vec<P>,
    /// Plain text on one line, of 1 to [`MAX_SEARCH_TEXT`] bytes.
    pub text: String,
    /// Tell capitals from small letters.
    pub exact: bool,
    /// Most hits from one resource before the next one is looked through.
    pub each: u16,
    /// Most hits in this answer, at most [`MAX_SEARCH_HITS`].
    pub limit: u16,
    /// [`SearchPage::next`] of the answer before, with the same `panes`.
    pub after: Option<SearchAt>,
}

/// Where a search goes on. Only its server reads more than `pane` from it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchAt {
    /// The resource, as its place in [`SearchQuery::panes`].
    pub pane: u16,
    /// Rows looked through, from its newest.
    pub up: u32,
    /// The number that its last row had then. Rows printed since have higher
    /// ones, so that none is looked through twice.
    pub rows: u32,
    /// Hits it had already, which count toward [`SearchQuery::each`].
    pub hits: u16,
}

/// Whole lines that follow one another, as many as a resource reads in one turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextBlock {
    /// The rows, with a newline after each that does not wrap into the next.
    pub text: String,
    /// The byte of `text` where each row begins.
    pub starts: Vec<u32>,
    /// Rows below the block.
    pub up: u32,
    /// The number of the last row now. It grows with each row printed, also when
    /// the history is full.
    pub last: u32,
}

/// A line that has the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    /// The resource, as its place in [`SearchQuery::panes`].
    pub pane: u16,
    /// How far the match is from the end, as this answer was made: in a
    /// Terminal, rows up from the last row of the screen (`0`).
    pub up: u32,
    /// The line, its soft wraps joined, cut to [`MAX_SEARCH_LINE`] bytes
    /// around the first match.
    pub text: String,
    /// The byte of `text` where that match begins.
    pub at: u16,
    /// Matches in the whole line.
    pub count: u32,
}

/// The answer, as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchPage {
    /// Resource by resource, the newest line first.
    pub hits: Vec<SearchHit>,
    /// Rows looked through for this answer.
    pub rows: u32,
    /// Where to go on; `None` once everything was looked through. An
    /// answer comes after a set time, so it may have no hits and this.
    pub next: Option<SearchAt>,
    /// What was not looked through, wholly or from some row on. One that is
    /// gone, or that the grant may not observe, is not told of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<SearchSkip>,
}

/// A resource that was left at that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSkip {
    /// Its place in [`SearchQuery::panes`].
    pub pane: u16,
    /// Why.
    pub why: SearchSkipReason,
}

/// Why a resource was not looked through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSkipReason {
    /// It did not answer in time; a later search may find it.
    Silent,
    /// This server knows no text of its kind to look in.
    NoText,
    /// A value this build does not know.
    #[serde(other)]
    Unknown,
}

impl<P> SearchQuery<P> {
    /// Whether every bound holds; the server refuses the rest.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        !self.text.is_empty()
            && self.text.len() <= MAX_SEARCH_TEXT
            && !self.text.contains('\n')
            && self.panes.len() <= MAX_SEARCH_PANES
            && self
                .after
                .is_none_or(|at| usize::from(at.pane) < self.panes.len())
    }
}

impl SearchQuery {
    pub(crate) fn encode(&self, enc: &mut Encoder<'_>) {
        enc.write_str(&self.text);
        enc.write_u8(u8::from(self.exact));
        enc.write_u16_be(self.each);
        enc.write_u16_be(self.limit);
        enc.write_option(self.after, |enc, at| {
            enc.write_u16_be(at.pane);
            enc.write_u32_be(at.up);
            enc.write_u32_be(at.rows);
            enc.write_u16_be(at.hits);
        });
    }

    pub(crate) fn decode(
        panes: Vec<ResourceId>,
        dec: &mut Decoder<'_>,
    ) -> Result<Self, DecodeError> {
        Ok(Self {
            panes,
            text: dec.read_str()?.to_owned(),
            exact: dec.read_bool("Search.exact")?,
            each: dec.read_u16_be()?,
            limit: dec.read_u16_be()?,
            after: dec.read_option("Search.after", |dec| {
                Ok(SearchAt {
                    pane: dec.read_u16_be()?,
                    up: dec.read_u32_be()?,
                    rows: dec.read_u32_be()?,
                    hits: dec.read_u16_be()?,
                })
            })?,
        })
    }
}
