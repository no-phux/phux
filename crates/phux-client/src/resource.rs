//! Resource kinds as a client sees them in a `GET_STATE` snapshot (ADR-0102).
//!
//! The one place the client decides which entries are panes (Terminal-kind)
//! and which are `AgentSession` children bound to one.

// The `phux resource` verbs: resumable exit wait, inspection, methods.
pub mod document;
pub mod methods;
pub mod show;
pub mod wait;

/// The `snake_case` name of the Terminal kind, as `phux ls --json` spells it.
pub const TERMINAL: &str = "terminal";
/// The `snake_case` name of the `AgentSession` kind.
pub const AGENT_SESSION: &str = "agent_session";
