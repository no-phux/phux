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

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_config::socket::default_socket_path;
use phux_perf::PerfReport;
use phux_protocol::caps::ServerFeatureExt;
use phux_protocol::wire::frame::PerfOp;
use usage::{Subcommands, ValueEnum};

use crate::commands::json_err::Refusal;
use crate::commands::{JsonOpt, cli_runtime, json_err};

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

/// Options for `phux perf`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PerfOptions {
    /// Print JSON instead of the table.
    pub(crate) json: bool,
    /// Poll every this many seconds and print interval deltas.
    pub(crate) watch: Option<f64>,
    /// Zero the server's metrics after each snapshot.
    pub(crate) reset: bool,
}

/// Shortest poll interval `--watch` will honour.
pub(crate) const MIN_WATCH: Duration = Duration::from_millis(100);

/// Longest trace `phux perf trace` will ask for: the server stops any trace
/// at its own deadline, so asking for more would only lose the stop.
const MAX_TRACE: Duration = phux_server::runtime::perf_control::TRACE_DEADLINE;

/// What one `phux perf` invocation does once connected.
enum Plan {
    Report(PerfOptions),
    Trace {
        span: Duration,
        out: Option<PathBuf>,
    },
    Alloc(AllocSwitch),
}

pub(crate) fn run_perf(
    opts: PerfOptions,
    action: Option<PerfAction>,
    socket: Option<PathBuf>,
) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let (json, plan) = match action {
        None => (opts.json, Plan::Report(opts)),
        Some(PerfAction::Trace { seconds, out, json }) => match trace_span(seconds.get()) {
            Ok(span) => (json.json, Plan::Trace { span, out }),
            Err(refusal) => return refusal.emit(json.json),
        },
        Some(PerfAction::Alloc { state, json }) => (json.json, Plan::Alloc(state)),
    };
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match rt.block_on(run_plan(json, plan, &socket_path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => json_err::report_no_server(json, &err, &socket_path, "perf"),
    }
}

async fn run_plan(json: bool, plan: Plan, socket_path: &Path) -> Result<(), AttachError> {
    let mut conn = Connection::connect(socket_path).await?;
    match plan {
        Plan::Report(opts) => report(opts, &mut conn).await,
        Plan::Trace { span, out } => {
            require_perf_control(&mut conn).await?;
            trace(json, span, out.as_deref(), &mut conn).await
        }
        Plan::Alloc(state) => {
            require_perf_control(&mut conn).await?;
            alloc(json, state, &mut conn).await
        }
    }
}

/// `PERF_CONTROL` is gated on `features_ext.PERF_CONTROL`: an older server
/// would fail to decode the tag and drop the connection.
async fn require_perf_control(conn: &mut Connection) -> Result<(), AttachError> {
    let features = phux_client::state::probe_hello_features_ext(conn).await?;
    if features.contains(ServerFeatureExt::PerfControl) {
        return Ok(());
    }
    Err(AttachError::Refused(
        "this server predates PERF_CONTROL; upgrade it with `phux upgrade` and try again"
            .to_owned(),
    ))
}

/// `--seconds` as a trace length, checked before anything connects so a bad
/// value reads as a bad argument, not as a server problem.
fn trace_span(seconds: Duration) -> Result<Duration, Refusal> {
    Some(seconds)
        .filter(|span| !span.is_zero() && *span <= MAX_TRACE)
        .ok_or_else(|| {
            Refusal::new(
                "invalid_argument",
                format!(
                    "--seconds {} is not a usable duration",
                    crate::commands::duration::human(
                        u64::try_from(seconds.as_millis()).unwrap_or(u64::MAX)
                    )
                ),
                format!(
                    "give more than 0 and at most {} seconds; the server stops any trace there",
                    MAX_TRACE.as_secs()
                ),
                2,
            )
        })
}

async fn trace(
    json: bool,
    span: Duration,
    out: Option<&Path>,
    conn: &mut Connection,
) -> Result<(), AttachError> {
    phux_client::state::perf_control_on(conn, PerfOp::TraceStart).await?;
    if !json {
        info!(
            "recording a server trace for {}s (Ctrl-C stops early)",
            span.as_secs_f64()
        );
    }
    tokio::select! {
        () = tokio::time::sleep(span) => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    let mut reply = phux_client::state::perf_control_on(conn, PerfOp::TraceStop).await?;
    if let Some(dest) = out {
        copy_trace(&reply, dest)?;
        reply["out"] = serde_json::Value::String(dest.display().to_string());
    }
    if json {
        outln!("{reply}");
        return Ok(());
    }
    let path = reply["out"].as_str().or_else(|| reply["path"].as_str());
    outln!("{}", path.unwrap_or_default());
    info!(
        "{} events, {} dropped; open it in https://ui.perfetto.dev",
        reply["events"], reply["dropped"]
    );
    Ok(())
}

/// Copy the server's trace file to `dest`. The server shares this host, so
/// the path it named is readable here.
fn copy_trace(reply: &serde_json::Value, dest: &Path) -> Result<(), AttachError> {
    let Some(src) = reply["path"].as_str() else {
        return Err(AttachError::Protocol(
            "PERF_CONTROL named no trace path".to_owned(),
        ));
    };
    std::fs::copy(src, dest).map(drop).map_err(|err| {
        AttachError::Refused(format!(
            "cannot copy the trace {src} to {}: {err}",
            dest.display()
        ))
    })
}

async fn alloc(json: bool, state: AllocSwitch, conn: &mut Connection) -> Result<(), AttachError> {
    let op = match state {
        AllocSwitch::On => PerfOp::AllocOn,
        AllocSwitch::Off => PerfOp::AllocOff,
    };
    let reply = phux_client::state::perf_control_on(conn, op).await?;
    if json {
        outln!("{reply}");
        return Ok(());
    }
    let on = reply["alloc"].as_bool().unwrap_or(false);
    outln!("heap accounting {}", if on { "on" } else { "off" });
    if reply["installed"].as_bool() == Some(false) {
        info!("this server binary has no counting allocator, so it reports no heap figures");
    }
    Ok(())
}

async fn report(opts: PerfOptions, conn: &mut Connection) -> Result<(), AttachError> {
    // docs/protocol.md: a client MUST observe the GET_PERF feature bit before
    // sending the command; an older server would treat tag 0x18 as a decode
    // error and drop the connection, which reads as a crash, not an answer.
    if let Some(features) = phux_client::state::probe_hello_features(conn).await?
        && !features.contains(phux_protocol::caps::ServerFeature::GetPerf)
    {
        return Err(AttachError::Refused(
            "this server predates GET_PERF (phux 0.24.0 or older); upgrade it with `phux upgrade` and try again"
                .to_owned(),
        ));
    }
    let Some(every) = opts.watch else {
        let report = phux_client::state::get_perf_on(conn, opts.reset).await?;
        print_report(opts.json, &report, None);
        return Ok(());
    };
    let Some(every) = Duration::try_from_secs_f64(every)
        .ok()
        .map(|d| d.max(MIN_WATCH))
    else {
        return Err(AttachError::Refused(format!(
            "--watch {every} is not a usable interval; give a finite number of seconds"
        )));
    };
    let mut prev = phux_client::state::get_perf_on(conn, opts.reset).await?;
    loop {
        tokio::time::sleep(every).await;
        let cur = phux_client::state::get_perf_on(conn, opts.reset).await?;
        // The header (interval length, CPU consumed) is always the delta of
        // the two reports. With --reset the server already zeroed the
        // metrics after `prev`, so `cur`'s metrics are the interval as-is;
        // otherwise fold the two lifetime tables into one.
        let mut interval = cur.delta(&prev);
        if opts.reset {
            interval.metrics.clone_from(&cur.metrics);
        }
        if !opts.json {
            // Home and clear between samples so the table reads like `top`.
            out!("\x1b[H\x1b[2J");
        }
        print_report(opts.json, &interval, Some(every));
        prev = cur;
    }
}

fn print_report(json: bool, report: &PerfReport, interval: Option<Duration>) {
    if json {
        outln!("{}", report.to_json());
    } else {
        for line in report_lines(report, interval) {
            outln!("{line}");
        }
    }
}

/// The human report: the labelled header fields, a blank line, then the
/// metric table with a blank line between name groups.
fn report_lines(report: &PerfReport, interval: Option<Duration>) -> Vec<String> {
    use phux_perf::render;
    let mut lines = crate::human::key_values(&render::header_fields(report, interval));
    lines.push(String::new());
    let mut table = (1..render::COLUMNS.len()).fold(
        crate::human::Table::new(&render::COLUMNS),
        crate::human::Table::right,
    );
    for row in render::rows(report, interval) {
        if row.starts_group {
            table.line("");
        }
        table.row(std::iter::once(row.name).chain(row.cols));
    }
    lines.extend(table.lines());
    lines
}

/// Run `phux perf` as parsed.
pub(crate) fn run(args: crate::commands::PerfArgs, socket: Option<std::path::PathBuf>) -> ExitCode {
    let crate::commands::PerfArgs {
        action,
        json,
        watch,
        reset,
    } = args;
    run_perf(
        PerfOptions {
            json: json.json,
            watch: watch.map(|every| every.get().as_secs_f64()),
            reset,
        },
        action,
        socket,
    )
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
