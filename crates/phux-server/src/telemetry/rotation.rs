//! Size-based rotation of the canonical server log while the server runs.

use std::path::Path;

use super::{harden_log_sink, rotate_log};

/// Size at which a log is rolled aside, bounding growth within one run and
/// across many short-lived servers.
pub(super) const LOG_ROTATE_THRESHOLD_BYTES: u64 = 8 * 1024 * 1024;

/// Rotated generations kept (`<path>.1` ..), capping total history. A
/// constant because the config schema is frozen (ADR-0071).
const LOG_ROTATE_MAX_GENERATIONS: usize = 4;

/// Check the server log at open and on each [`run_log_rotation_task`] tick.
pub(super) fn rotate_server_log_if_needed(path: &Path) -> std::io::Result<bool> {
    rotate_log(
        path,
        LOG_ROTATE_THRESHOLD_BYTES,
        LOG_ROTATE_MAX_GENERATIONS,
        harden_log_sink,
    )
}
