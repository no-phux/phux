//! Who opens an address or a file's content, and how that is given to it.
//!
//! What a flavor opens is said where the program is named that makes it, in a
//! plugin's `[[creators]]`. The server tells each client which one counts
//! ([`CreatorLine::opens`](crate::v2::CreatorLine::opens)), so nobody needs to
//! know a creator by its name.
//!
//! For an address the block is made with an [`Address`], and one that is there
//! goes to another by [`NAVIGATE`]. For content it is made with a [`Named`],
//! and [`WRITE`] gives it what it shows, as often as that changes.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::v2::FlavorName;

/// The method that gives a block its content. The argument is the content
/// itself, and its format says what it is.
pub const WRITE: &str = "write";
/// The method that has a block go to an [`Address`].
pub const NAVIGATE: &str = "navigate";

/// The format of a page that may reach the network.
pub const HTML: &str = "text/html";
/// The same, from somebody who means it to have no network: a block that has it
/// must refuse it.
pub const HTML_ALONE: &str = "text/html;network=none";

/// What a flavor opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Opens {
    /// Which of the creator's flavors.
    pub flavor: FlavorName,
    /// The schemes of the addresses that it goes to, such as `https`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub schemes: Vec<String>,
    /// The formats that it shows, such as `text/markdown`. An HTML page that is
    /// to have no network is `text/html;network=none`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formats: Vec<String>,
}

/// The options of a block that goes to an address, as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    /// It may lack its scheme, as people leave it out.
    pub url: String,
}

/// The options of a block that is given its content, as JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Named {
    /// What it is called.
    pub name: String,
    /// Whether what it shows may reach the network. Only said of [`HTML`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
}
