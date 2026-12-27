//! Server performance telemetry for `GET_PERF`: the host's hops, plus the
//! rows of every app it serves.
//!
//! Metric names are diagnostic, not a wire contract; see
//! `docs/troubleshooting.md#lag`.

use phux_perf::Counter;

// --- pump: raw broadcast fanout -------------------------------------------

// --- wire: socket writes --------------------------------------------------

// --- control plane --------------------------------------------------------

// --- audit -----------------------------------------------------------------

/// Audit records that could not be written (`docs/security.md#audit-log`); `phux doctor`
/// warns while it is non-zero.
pub(crate) static AUDIT_WRITE_FAILURES: Counter = Counter::new();

// --- gauges, refreshed when a report is taken -----------------------------

#[cfg(test)]
mod tests {
    use super::*;
}
