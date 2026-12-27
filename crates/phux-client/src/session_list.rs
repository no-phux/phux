//! The `phux ls --json` document (`SessionListJson`, `schema_version` 4),
//! built from one `GET_STATE` view and the organization records read
//! beside it.
//!
//! One builder for both surfaces: `phux ls --json` serializes it to stdout
//! and the MCP `phux_ls` tool returns it in-process, so the two cannot
//! drift (ADR-0022 §5).

pub use phux_core::session_list::SessionListJson;

pub mod unseen;

#[cfg(test)]
mod tests;
