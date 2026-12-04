//! Human rendering of a report: the labelled header and the metric rows
//! `phux perf` lays out with its shared table renderer.

#![allow(
    clippy::cast_precision_loss,
    reason = "rendering counts and durations as floats for display; a 52-bit mantissa is plenty"
)]

use crate::{MetricValue, PerfReport, Unit};

/// The metric table's column headers; every column after the first holds
/// numbers and sits right-aligned.
pub const COLUMNS: [&str; 8] = [
    "METRIC", "COUNT", "RATE/S", "TOTAL", "P50", "P90", "P99", "MAX",
];

/// The report's labelled header fields: which process, how long it has run
/// (or the interval a delta covers), and its CPU, memory and heap figures.
///
/// A live report's uptime is the current process image's: it restarts when
/// a server upgrades in place, unlike the socket's age `phux status` shows.
#[must_use]
pub fn header_fields(
    report: &PerfReport,
    interval: Option<std::time::Duration>,
) -> Vec<(&'static str, String)> {
    let mut fields = vec![("Process", format!("{} (pid {})", report.role, report.pid))];
    fields.push(interval.map_or_else(
        || {
            (
                "Process uptime",
                format!(
                    "{} (since this process started or was upgraded)",
                    fmt_duration_ms(report.uptime_ms)
                ),
            )
        },
        |d| {
            (
                "Interval",
                format!("last {}", fmt_duration_ms(crate::duration_ms(d))),
            )
        },
    ));
    if let Some(p) = &report.process {
        let cpu_pct = if report.uptime_ms == 0 {
            0.0
        } else {
            (p.cpu_total_us() as f64 / 1000.0) / report.uptime_ms as f64 * 100.0
        };
        fields.push((
            "CPU",
            format!(
                "{cpu_pct:.1}% (user {}, system {})",
                fmt_us(p.cpu_user_us),
                fmt_us(p.cpu_system_us)
            ),
        ));
        fields.push(("Peak RSS", fmt_bytes(p.max_rss_bytes)));
        fields.push((
            "Context switches",
            format!(
                "{} voluntary, {} involuntary",
                p.voluntary_ctx_switches, p.involuntary_ctx_switches
            ),
        ));
    }
    if let Some(rss) = report.rss_bytes {
        fields.push(("RSS", fmt_bytes(rss)));
    }
    if let Some(a) = &report.alloc {
        fields.push((
            "Heap",
            format!(
                "live {}, peak {}; {} allocs ({}), {} frees",
                fmt_signed_bytes(a.live_bytes),
                fmt_signed_bytes(a.peak_bytes),
                a.allocs,
                fmt_bytes(a.alloc_bytes),
                a.frees,
            ),
        ));
    }
    fields
}

/// One metric's cells under [`COLUMNS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The metric's name.
    pub name: String,
    /// Count, rate, total, p50, p90, p99, max; `-` where it does not apply.
    pub cols: [String; 7],
    /// Whether this metric opens a new name group (`pty.`, `wire.`), which
    /// the table sets apart with a blank line.
    pub starts_group: bool,
}

/// The metric rows of `report`, in report order.
///
/// When `interval` is set the report is a [`PerfReport::delta`] and counters
/// gain a per-second rate; otherwise counters are lifetime totals. Histogram
/// `total` is the sum of samples in their declared unit; nested timings
/// overlap and are not CPU time.
#[must_use]
pub fn rows(report: &PerfReport, interval: Option<std::time::Duration>) -> Vec<Row> {
    let mut last_group = "";
    report
        .metrics
        .iter()
        .map(|m| {
            let mut row = Row::from_metric(m, interval);
            let group = m.name.split('.').next().unwrap_or_default();
            row.starts_group = !last_group.is_empty() && group != last_group;
            last_group = group;
            row
        })
        .collect()
}

impl Row {
    fn from_metric(m: &crate::MetricSnapshot, interval: Option<std::time::Duration>) -> Self {
        let rate = |n: u64| -> String {
            match interval {
                Some(d) if !d.is_zero() => {
                    let per_s = n as f64 / d.as_secs_f64();
                    if per_s >= 100.0 {
                        format!("{per_s:.0}")
                    } else {
                        format!("{per_s:.1}")
                    }
                }
                _ => "-".to_owned(),
            }
        };
        let cols = match &m.value {
            MetricValue::Histogram(h) => [
                h.count.to_string(),
                rate(h.count),
                fmt_unit(h.sum, m.unit),
                fmt_unit(h.percentile(50), m.unit),
                fmt_unit(h.percentile(90), m.unit),
                fmt_unit(h.percentile(99), m.unit),
                fmt_unit(h.max, m.unit),
            ],
            MetricValue::Counter(n) => [
                fmt_unit(*n, m.unit),
                rate(*n),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
            ],
            MetricValue::Gauge(n) => [
                fmt_unit(*n, m.unit),
                "gauge".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
                "-".to_owned(),
            ],
        };
        Self {
            name: m.name.clone(),
            cols,
            starts_group: false,
        }
    }
}

fn fmt_unit(v: u64, unit: Unit) -> String {
    match unit {
        Unit::Micros => fmt_us(v),
        Unit::Bytes => fmt_bytes(v),
        Unit::Count => v.to_string(),
    }
}

/// `842us`, `1.7ms`, `2.30s`.
fn fmt_us(us: u64) -> String {
    if us < 1_000 {
        format!("{us}us")
    } else if us < 1_000_000 {
        format!("{:.1}ms", us as f64 / 1_000.0)
    } else {
        format!("{:.2}s", us as f64 / 1_000_000.0)
    }
}

fn fmt_duration_ms(ms: u64) -> String {
    let s = ms / 1000;
    if s < 60 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else if s < 3600 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else if s < 86_400 {
        format!("{}h{:02}m", s / 3600, (s % 3600) / 60)
    } else {
        format!("{}d{:02}h", s / 86_400, (s % 86_400) / 3600)
    }
}

/// `512B`, `1.5KiB`, `28.7MiB`.
fn fmt_bytes(b: u64) -> String {
    const KIB: f64 = 1024.0;
    let f = b as f64;
    if b < 1024 {
        format!("{b}B")
    } else if f < KIB * KIB {
        format!("{:.1}KiB", f / KIB)
    } else if f < KIB * KIB * KIB {
        format!("{:.1}MiB", f / (KIB * KIB))
    } else {
        format!("{:.2}GiB", f / (KIB * KIB * KIB))
    }
}

/// [`fmt_bytes`] for a net figure that can go negative.
fn fmt_signed_bytes(b: i64) -> String {
    let magnitude = fmt_bytes(b.unsigned_abs());
    if b < 0 {
        format!("-{magnitude}")
    } else {
        magnitude
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_format_readably() {
        assert_eq!(fmt_us(842), "842us");
        assert_eq!(fmt_us(1_700), "1.7ms");
        assert_eq!(fmt_us(2_300_000), "2.30s");
        assert_eq!(fmt_bytes(512), "512B");
        assert_eq!(fmt_bytes(30_000_000), "28.6MiB");
        assert_eq!(fmt_duration_ms(90_000), "1m30s");
        assert_eq!(fmt_duration_ms(6 * 86_400_000 + 3_600_000), "6d01h");
    }
}
