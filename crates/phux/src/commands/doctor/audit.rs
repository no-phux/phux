//! The audit log check.

use super::{Check, count};
use crate::commands::cli_runtime;

/// Is the audit log being written? A failed write never stops a command,
/// so the server's failure count is the only sign (`docs/security.md#audit-log`).
pub(super) fn check_audit(socket_path: &std::path::Path) -> Check {
    let log = phux_server::audit::dir_of(socket_path).join(phux_server::audit::LOG_FILE);
    match audit_write_failures(socket_path) {
        Some(failures) if failures > 0 => Check::warn(
            "audit",
            format!(
                "the server failed to write {} to {}",
                count(failures, "audit record", "audit records"),
                log.display()
            ),
            "commands still ran, unrecorded; the reason is in `phux logs --server` \
             (usually a full disk or a changed directory mode)",
        ),
        _ if log.exists() => Check::pass("audit", log.display().to_string()),
        _ => Check::pass(
            "audit",
            "no audit log yet; the server writes one from its first connection",
        ),
    }
}

/// What the running server says, if it does.
fn audit_write_failures(socket_path: &std::path::Path) -> Option<u64> {
    if !socket_path.exists() {
        return None;
    }
    let runtime = cli_runtime().ok()?;
    runtime
        .block_on(crate::commands::verbs::audit_failures(socket_path))
        .ok()
}
