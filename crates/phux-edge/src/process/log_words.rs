//! What `phuxd` and the log say to each other, a JSON object in each line.

use serde::{Deserialize, Serialize};

use super::words::said;
use crate::audit::{AuditReads, Entry};

/// The longest line, its end included. The log finds its last record again in
/// the end of its file, and so none may be much longer.
pub const LONGEST: usize = 128 * 1024;

/// What the server says.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum ToLog {
    /// How the owner's reads are kept: first of all, and when that changes.
    Reads {
        /// How.
        reads: AuditReads,
    },
    /// Something happened.
    Record {
        /// What.
        record: Box<Happened>,
    },
    /// There was no room for some that happened.
    Missing {
        /// How many.
        missing: Missing,
    },
    /// Write what is only counted so far, and end.
    Ends {
        /// Nothing else can be said.
        ends: bool,
    },
}

/// A record before it is one.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Happened {
    /// The number of this line, higher than any before.
    pub n: u64,
    /// When, in milliseconds since 1970.
    pub at: i64,
    /// Whose reads it is counted with.
    #[serde(deserialize_with = "said")]
    pub client: Option<String>,
    /// Whether it may be counted instead of written: it is only read.
    pub folds: bool,
    /// The rest of it.
    pub entry: Entry,
}

/// Some that are not in the log.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Missing {
    /// The number of this line.
    pub n: u64,
    /// How many.
    pub count: u64,
    /// When the first was, in milliseconds since 1970.
    pub from: i64,
    /// When the last was.
    pub to: i64,
}

/// What the log says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum FromLog {
    /// Its build, first of all.
    Log {
        /// The same as the server's.
        log: String,
    },
    /// Nothing up to there is needed again: it is written, or it was no record.
    Wrote {
        /// The number of a line.
        wrote: u64,
        /// But these, which are only counted so far.
        counted: Vec<u64>,
        /// Whether all that was counted before this word is written now.
        settled: bool,
    },
    /// It can't write, and ends.
    Failed {
        /// Why, for a person.
        failed: String,
    },
}

/// The number of a line that is no good otherwise.
pub(super) fn number_in(line: &[u8]) -> Option<u64> {
    let line: serde_json::Value = serde_json::from_slice(line).ok()?;
    let of = |word| line.get(word)?.get("n")?.as_u64();
    of("record").or_else(|| of("missing"))
}
