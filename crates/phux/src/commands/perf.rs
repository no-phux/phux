//! `phux perf` — the server's performance telemetry, live.
//!
//! One `GET_PERF` per sample. Without `--watch` the report is a lifetime
//! view since the server started (or since the last `--reset`). With
//! `--watch` the verb polls and prints each interval as a delta of two
//! reports, so counters become rates and every histogram covers only that
//! window: a stall shows up in the interval it happened in instead of being
//! averaged away by hours of quiet.
//!
//! `phux perf trace` and `phux perf alloc` drive `PERF_CONTROL`: a span
//! trace written as Chrome trace-event JSON, and the heap-accounting switch.
//! See `docs/development.md` §"Performance" and `docs/troubleshooting.md`
//! §"Lag and crash evidence" for what the rows mean and how to use them.

use std::path::PathBuf;

use usage::{Subcommands, ValueEnum};

use crate::commands::JsonOpt;

/// Subcommands of `phux perf`. Absent, the verb prints the telemetry report.
#[derive(Debug, Subcommands)]
pub(crate) enum PerfAction {
    /// Record a span trace of the server and save it as Chrome trace JSON
    ///
    /// Arms the server's span capture, waits, then stops it. The server
    /// writes the trace under its state directory, beside the server log,
    /// and this prints the path; open it in <https://ui.perfetto.dev>.
    /// Ctrl-C ends the wait early and still saves the trace.
    Trace {
        /// How long to record. A bare number is seconds.
        #[usage(long, value_name = "DURATION", default = "5s")]
        seconds: crate::commands::duration::DurationArg,
        /// Copy the trace here as well.
        #[usage(short = 'o', long = "out", value_name = "PATH")]
        out: Option<PathBuf>,
        #[usage(flatten)]
        json: JsonOpt,
    },
    /// Switch the server's heap accounting on or off
    ///
    /// Heap figures appear in `phux perf` while accounting is on. A server
    /// started with `PHUX_DEV=1` starts with it on. A server binary without
    /// the counting allocator answers `installed: false` and reports no heap.
    Alloc {
        /// `on` or `off`.
        #[usage(value_enum)]
        state: AllocSwitch,
        #[usage(flatten)]
        json: JsonOpt,
    },
}

/// The heap-accounting switch position for `phux perf alloc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum AllocSwitch {
    On,
    Off,
}

#[cfg(test)]
mod tests {
    use phux_perf::{MetricSnapshot, MetricValue, PerfReport, Unit};

    use super::report_lines;

    fn report() -> PerfReport {
        let counter = |name: &str, n| MetricSnapshot {
            name: name.to_owned(),
            unit: Unit::Count,
            value: MetricValue::Counter(n),
        };
        PerfReport {
            schema_version: phux_perf::SCHEMA_VERSION,
            role: "server".to_owned(),
            pid: 42,
            captured_unix_ms: 0,
            uptime_ms: 828_000,
            process: None,
            metrics: vec![counter("pty.reads", 15), counter("wire.writes", 7)],
            stream_diagnostics: None,
            rss_bytes: Some(2048),
            alloc: None,
        }
    }

    /// The header names what its uptime measures, and the metric table
    /// right-aligns numbers with a blank line between name groups.
    #[test]
    fn the_report_labels_its_uptime_and_aligns_the_table() {
        assert_eq!(
            report_lines(&report(), None),
            [
                "Process:         server (pid 42)",
                "Process uptime:  13m48s (since this process started or was upgraded)",
                "RSS:             2.0KiB",
                "",
                "METRIC       COUNT  RATE/S  TOTAL  P50  P90  P99  MAX",
                "pty.reads       15       -      -    -    -    -    -",
                "",
                "wire.writes      7       -      -    -    -    -    -",
            ]
        );
        let watched = report_lines(&report(), Some(std::time::Duration::from_secs(2)));
        assert_eq!(watched[1], "Interval:  last 2.0s");
    }
}
