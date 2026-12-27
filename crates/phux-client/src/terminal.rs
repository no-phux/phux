//! One shared create/place/execute operation for CLI, MCP and Rust callers.
//! There is no client-side placement publication or compensating process kill.

pub use phux_protocol::api::{
    CreatedPlacement, ExecutionObservation, ExecutionOutcome, ExecutionState, SplitAxis,
    TerminalCreate, TerminalCreated, TerminalOperation, TerminalPlacement,
};
