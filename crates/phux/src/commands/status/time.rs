//! How `phux status` writes times, and how long it takes.

/// `secs` since the epoch as a fixed-format UTC timestamp. UTC rather than
/// local time so the render is deterministic (testable) and greppable across
/// machines; the relative `up ...` beside it is what a human actually reads.
pub(in crate::commands) fn format_utc(secs: i64) -> String {
    jiff::Timestamp::from_second(secs).ok().map_or_else(
        || "unknown".to_owned(),
        |dt| dt.strftime("%Y-%m-%d %H:%M:%S UTC").to_string(),
    )
}
