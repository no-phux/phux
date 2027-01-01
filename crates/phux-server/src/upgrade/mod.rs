//! Graceful server upgrade (ADR-0032): how the file begins that a server hands
//! to the program that takes its place, and what that one says of it first.

mod preflight;
pub use preflight::{
    NO_LINE_ONE, PREFLIGHT_PASSED, READS_ENGINES, SERVES_ANY_NAME, TAKES_STORE_LOCK, preflight,
};

/// How the file of a 2.0 server begins. A 1.x one is JSON.
pub(crate) const TWO: &[u8] = b"phux2 handover/1\n";
/// The same with terminals in it: eight bytes say where they end, and what
/// comes after them is as in [`TWO`].
pub(crate) const TWO_WITH_COPIES: &[u8] = b"phux2 handover/2\n";

pub(crate) use phux_resource::handoff_env::{HANDOFF_ENV_VARS, SNAPSHOT_DIR_ENV, SOURCE_EXE_ENV};
