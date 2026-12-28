//! The requests for edits of sessions and panes.

pub use phux_client_runtime::control::mint_operation;

mod inventory;
mod requests;
pub use requests::{RelaunchRequest, RmRequest};

pub use inventory::KeyNames;
