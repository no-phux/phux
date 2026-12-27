//! Size-based rotation of the canonical server log while the server runs.

use std::path::Path;
use std::time::Duration;

use super::{harden_log_sink, rotate_log, server_log_path};

/// Size at which a log is rolled aside, bounding growth within one run and
/// across many short-lived servers.
pub(super) const LOG_ROTATE_THRESHOLD_BYTES: u64 = 8 * 1024 * 1024;

/// Rotated generations kept (`<path>.1` ..), capping total history. A
/// constant because the config schema is frozen (ADR-0071).
const LOG_ROTATE_MAX_GENERATIONS: usize = 4;

/// How often a running server looks at it.
const LOOKS: Duration = Duration::from_mins(5);

/// Check the server log at open and on each [`run_log_rotation_task`] tick.
pub(super) fn rotate_server_log_if_needed(path: &Path) -> std::io::Result<bool> {
    rotate_log(
        path,
        LOG_ROTATE_THRESHOLD_BYTES,
        LOG_ROTATE_MAX_GENERATIONS,
        harden_log_sink,
    )
}

/// Keep the log of this process from growing without an end. The first look is
/// at once. A copy of megabytes must not hold up what else runs here, so it is
/// made on another thread.
pub(crate) async fn run_log_rotation_task() {
    let mut looks = tokio::time::interval(LOOKS);
    loop {
        looks.tick().await;
        let look = || rotate_server_log_if_needed(&server_log_path());
        if let Ok(Err(why)) = tokio::task::spawn_blocking(look).await {
            tracing::debug!(%why, "server log rotation check failed");
        }
    }
}
