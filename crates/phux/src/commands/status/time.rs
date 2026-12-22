//! How `phux status` writes times, and how long it takes.

use phux_client::attach::AttachError;

/// `secs` since the epoch as a fixed-format UTC timestamp. UTC rather than
/// local time so the render is deterministic (testable) and greppable across
/// machines; the relative `up ...` beside it is what a human actually reads.
pub(in crate::commands) fn format_utc(secs: i64) -> String {
    jiff::Timestamp::from_second(secs).ok().map_or_else(
        || "unknown".to_owned(),
        |dt| dt.strftime("%Y-%m-%d %H:%M:%S UTC").to_string(),
    )
}

/// A duration in seconds as the two most significant units: `2d 3h`,
/// `3h 24m`, `5m 12s`, `42s`. Negative (clock skew) clamps to `0s`.
pub(super) fn format_uptime(secs: i64) -> String {
    let secs = u64::try_from(secs.max(0)).unwrap_or(0);
    let (days, hours, minutes) = (secs / 86_400, (secs % 86_400) / 3_600, (secs % 3_600) / 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{secs}s"),
        (0, 0, m) => format!("{m}m {}s", secs % 60),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// Hold the whole report to a `PHUX_TIMEOUT` that is set, not each of its
/// requests: an agent hook asks for one short wait and has 5 s in all.
pub(super) async fn within_timeout<T>(
    report: impl Future<Output = Result<T, AttachError>>,
) -> Result<T, AttachError> {
    let set = std::env::var(crate::environment::TIMEOUT_ENV).ok();
    let limit = set.and_then(|raw| crate::environment::deadline_from(Some(&raw)).ok().flatten());
    let Some(limit) = limit else {
        return report.await;
    };
    tokio::time::timeout(limit, report)
        .await
        .unwrap_or_else(|_| Err(AttachError::Io(std::io::ErrorKind::TimedOut.into())))
}
