//! Graceful server upgrade (ADR-0032): the versioned state blob handed from
//! the old image to the re-exec'd one. Orchestration lives in
//! `runtime::upgrade`.

pub mod blob;

/// How the file of a 2.0 server begins. A 1.x one is JSON.
pub(crate) const TWO: &[u8] = b"phux2 handover/1\n";
/// The same with terminals in it: eight bytes say where they end, and what
/// comes after them is as in [`TWO`].
pub(crate) const TWO_WITH_COPIES: &[u8] = b"phux2 handover/2\n";

pub(crate) use phux_resource::handoff_env::{HANDOFF_ENV_VARS, SNAPSHOT_DIR_ENV, SOURCE_EXE_ENV};
