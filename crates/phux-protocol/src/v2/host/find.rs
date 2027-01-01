//! A block that looks through itself, as a page of a browser does.
//!
//! A creator of any kind declares [`FIND`](super::FIND) on a flavor whose
//! picture is all that anybody else has of it. It marks each match there and
//! brings the one that was gone to into view, for everybody who looks.

use serde::{Deserialize, Serialize};

/// What it is asked, as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// One line. An empty one ends the search and takes the marks away.
    pub text: String,
    /// Whether capitals matter.
    #[serde(default)]
    pub exact: bool,
    /// 0 looks from what is in view, 1 goes on to the next match and -1 to the
    /// one before, and around.
    #[serde(default)]
    pub step: i8,
}

/// What it answers, as JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Found {
    /// Which match is shown, counted from 1. 0 when there is none.
    pub at: u64,
    /// How many there are.
    pub of: u64,
    /// Not everything was looked through.
    #[serde(default)]
    pub more: bool,
}
