//! What a program answers that is asked to take a server's place.

use std::fs::File;
use std::io::Read as _;

use phux_terminal_api::TerminalEngineFactory;

use crate::upgrade::{TWO, TWO_WITH_COPIES};

/// Printed by a binary that ran [`preflight`]. Without it the candidate
/// predates the check and ignored the request.
pub const PREFLIGHT_PASSED: &str = "upgrade-blob-readable";

/// Printed after it for a server that carries engines beside the pictures, in
/// a file marked `TWO`, and only for a program that says so. Servers since
/// mark a file with engines `TWO_WITH_COPIES`.
///
/// A build whose engine has another format must not print it: those servers
/// don't fall back to pictures, and could never be upgraded to it.
pub const READS_ENGINES: &str = "upgrade-engines-readable";

/// Printed after it by a program that serves a socket of any name. One before
/// it takes each but the usual one for that of a 1.x server, and would end
/// everything in the server that it goes on from.
pub const SERVES_ANY_NAME: &str = "upgrade-any-socket-name";

/// Printed after it by a program that takes the lock of the store over, open
/// as it is. One before it would wait for that lock, which its own process has.
pub const TAKES_STORE_LOCK: &str = "upgrade-store-lock-taken-over";

/// Said by a build without a 1.x server of what a 1.x one wrote. That server
/// goes on with its own program.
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
    // The phux 1.x that updates prints this as why its server refused, and it is all that its person
    // hears of 2.0.
    Err(format!(
        "{NO_LINE_ONE}. This is no fault: phux 2.0 has a server of its own. Open a new terminal and \
         type `phux`: your sessions come along. Your 1.x server and everything in it go on"
    ))
}

fn two(file: File, engine: &dyn TerminalEngineFactory) -> Result<(), String> {
    crate::server::handover::preflight(file, engine)
}
