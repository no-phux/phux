//! What a program answers that is asked to take a server's place.

use std::fs::File;
use std::io::Read as _;

use phux_terminal_api::TerminalEngineFactory;

use super::StateBlob;
use crate::upgrade::{TWO, TWO_WITH_COPIES};

/// Printed by a binary that ran [`preflight`]. Without it the candidate
/// predates the check and ignored the request.
pub const PREFLIGHT_PASSED: &str = "upgrade-blob-readable";

/// Printed after it for a server that carries engines beside the pictures, in
/// a file marked [`TWO`], and only for a program that says so. Servers since
/// mark a file with engines [`TWO_WITH_COPIES`].
///
/// A build whose engine has another format must not print it: those servers
/// don't fall back to pictures, and could never be upgraded to it.
pub const READS_ENGINES: &str = "upgrade-engines-readable";

/// Said by a build without a 1.x server of what a 1.x one wrote. That server
/// goes on with its own program, and whoever updated hears no more of it than
/// that.
pub const NO_LINE_ONE: &str = "this build has no phux 1.x server";

/// Whether this image could rebuild its records from `file`, read from its
/// start.
///
/// A candidate binary answers this before the running image commits to the
/// re-exec, the last moment a refusal costs nothing. It proves the blob, not
/// the machine: opening the store and adopting descriptors can still fail in
/// the resume.
///
/// # Errors
/// Why the blob would not resume, for the operator.
pub fn preflight(mut file: File, engine: &dyn TerminalEngineFactory) -> Result<(), String> {
    let unread = |error: std::io::Error| format!("read upgrade blob: {error}");
    let mut bytes = Vec::new();
    let mut start = (&mut file).take(TWO.len() as u64);
    start.read_to_end(&mut bytes).map_err(unread)?;
    if bytes == TWO || bytes == TWO_WITH_COPIES {
        return two(file, engine);
    }
    Err(format!(
        "{NO_LINE_ONE}. Nothing was changed: the server and everything in it go on"
    ))
}

/// The same for what a 1.x server wrote.
pub(super) fn one(bytes: &[u8]) -> Result<(), String> {
    let blob = StateBlob::from_bytes(bytes).map_err(|error| error.to_string())?;
    crate::state::upgrade_blob::dry_run_records(&blob).map_err(|error| error.to_string())
}

#[cfg(feature = "line2")]
fn two(file: File, engine: &dyn TerminalEngineFactory) -> Result<(), String> {
    crate::server2::handover::preflight(file, engine)
}

#[cfg(not(feature = "line2"))]
fn two(_: File, _: &dyn TerminalEngineFactory) -> Result<(), String> {
    let why = "this build has no 2.0 server, and what a 2.0 server keeps can't be read without \
        one. Nothing was changed: the server and everything in it go on";
    Err(why.to_owned())
}
