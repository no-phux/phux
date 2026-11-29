//! Size-based rotation of the canonical server log while the server runs.

use std::path::Path;

use super::{harden_log_sink, rotate_log, server_log_path};

/// Size at which a log is rolled aside, bounding growth within one run and
/// across many short-lived servers.
pub(super) const LOG_ROTATE_THRESHOLD_BYTES: u64 = 8 * 1024 * 1024;

/// Rotated generations kept (`<path>.1` ..), capping total history. A
/// constant because the config schema is frozen (ADR-0071).
const LOG_ROTATE_MAX_GENERATIONS: usize = 4;

/// How often [`run_log_rotation_task`] checks the server log's size.
pub(super) const LOG_ROTATE_CHECK_INTERVAL: std::time::Duration =
    std::time::Duration::from_secs(300);

/// Check the server log at open and on each [`run_log_rotation_task`] tick.
pub(super) fn rotate_server_log_if_needed(path: &Path) -> std::io::Result<bool> {
    rotate_log(
        path,
        LOG_ROTATE_THRESHOLD_BYTES,
        LOG_ROTATE_MAX_GENERATIONS,
        harden_log_sink,
    )
}

/// Periodically rotate the canonical `server.log` while the server runs; spawn
/// once on the server runtime.
///
/// The first tick is immediate. Each check runs in `spawn_blocking`, since a
/// rotation copies megabytes and must not stall the current-thread reactor
/// (ADR-0003).
pub async fn run_log_rotation_task() {
    let mut ticker = tokio::time::interval(LOG_ROTATE_CHECK_INTERVAL);
    loop {
        ticker.tick().await;
        let outcome =
            tokio::task::spawn_blocking(|| rotate_server_log_if_needed(&server_log_path())).await;
        if let Ok(Err(err)) = outcome {
            tracing::debug!(error = %err, "server log rotation check failed");
        }
        // A panicked or failed check is ignored.
    }
}
