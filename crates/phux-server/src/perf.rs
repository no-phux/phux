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

    #[test]
    fn table_names_are_unique_and_dotted() {
        let mut names: Vec<&str> = tables(&crate::state::SharedState::new())
            .into_iter()
            .flatten()
            .map(|metric| metric.name)
            .collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n, "duplicate metric name across the tables");
        assert!(names.iter().all(|name| name.contains('.')));
    }
}
