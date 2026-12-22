//! A question an agent is waiting on, as the inbox and the question card
//! show it.

use std::time::Instant;

use phux_protocol::ids::ResourceId;

/// A question an agent is waiting on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub id: String,
    pub text: String,
    pub suggestions: Vec<String>,
    /// When it started waiting, when known.
    pub since: Option<Instant>,
    /// A screen the agent asks the person to use to answer (a document
    /// resource, normally a mirrored surface under its pane).
    pub surface: Option<ResourceId>,
}

/// How ACP question ids start (`phux-agent-host`): the agent runs behind the
/// protocol, not at a shell, and the terminal refuses typing.
const ACP_QUESTION: &str = "acp-question:";

impl Ask {
    /// Whether typing into the terminal can answer it.
    pub fn typed(&self) -> bool {
        !self.id.starts_with(ACP_QUESTION)
    }

    /// Whether Rune can send an answer to it: typed, and naming itself. An
    /// ask with no id can't be told from the next one, so the runtime
    /// refuses to type into it; it is answered in its pane.
    pub fn answerable(&self) -> bool {
        self.typed() && !self.id.is_empty()
    }
}
