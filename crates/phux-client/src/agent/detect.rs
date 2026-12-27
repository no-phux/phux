//! The client-side projection behind `phux agent list` / `show` / `explain`
//! and their MCP tools.
//!
//! Agent state has one authority: the server's detector, published as the
//! pane's `phux.agent/v1` record (ADR-0046, ADR-0040), which `agent wait`
//! also reads. This module reports that record — it never re-derives state
//! from screen text. The manifest is replayed against the current screen only
//! to name the rule and region behind the state. With no record, state is
//! `unknown`, except for two declarations: the ADR-0035 `phux-ask` title
//! sentinel and a `[[plugins]]` agent declaration.
//!
//! This is a LEVEL read (`docs/program-sequences.md#the-agent-record`): nothing here is evidence
//! that a turn finished. The completion gate is `phux agent wait`.

use phux_agent_rules::explain::Explanation;

mod config;
mod model;
mod snapshot;

pub use self::model::{AgentIdentity, AgentKind, AgentSessionJson, AgentSource, AgentStateReport};
pub use self::snapshot::agents_document;

/// The manifest flags that held on this screen, as `explain` names them.
#[must_use]
pub fn positive_flags(explained: &Explanation) -> Vec<&'static str> {
    let mut flags = Vec::new();
    if explained.visible_idle {
        flags.push("visible-idle");
    }
    if explained.freeze {
        flags.push("skip-state-update");
    }
    flags
}

#[cfg(test)]
mod tests;
