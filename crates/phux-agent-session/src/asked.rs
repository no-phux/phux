//! A question that a program asks through its title.

use serde::{Deserialize, Serialize};

/// What a pane waits on a human for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedPayload {
    /// The program's name for the question.
    pub id: String,
    /// What it asks.
    pub question: String,
    /// The answers it offers.
    pub suggestions: Vec<String>,
    /// How long it has waited.
    pub elapsed_seconds: Option<u64>,
    /// A document resource to open to answer. Absent from blobs written
    /// before it existed.
    #[serde(default)]
    pub resource: Option<phux_protocol::ids::ResourceId>,
}
