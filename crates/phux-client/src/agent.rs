//! What `phux agent list|show|explain` and the MCP agent tools say of agents, so
//! that both print one projection.
//!
//! [`detect`] builds a pane's [`detect::AgentStateReport`] from its
//! `phux.agent/v1` record and the detector's evidence.

pub mod detect;
pub mod document;
