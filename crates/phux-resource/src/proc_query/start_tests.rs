//! Start-time, btime, and parent queries: the `/proc` parsers everywhere
//! and the live queries against this process.

use super::start::{is_over, parse_btime, parse_stat_starttime, ticks_since_boot_to_unix_ms};
use super::{process_parent, process_start_ms, process_start_time};

/// A real `/proc/<pid>/stat` prefix, truncated after `starttime`.
fn stat_line(comm: &str, starttime: u64) -> String {
    let mut fields = vec!["S".to_owned()]; // field 3
    // Fields 4..=21 — eighteen more before `starttime` (field 22).
    for i in 4..=21u64 {
        fields.push(i.to_string());
    }
    fields.push(starttime.to_string());
    fields.push("999999".to_owned()); // field 23, must not be read
    format!("1234 ({comm}) {}", fields.join(" "))
}

#[test]
fn reads_field_22_of_proc_stat() {
    assert_eq!(
        parse_stat_starttime(&stat_line("claude", 4_242_424)),
        Some(4_242_424),
    );
}

#[test]
fn a_zombie_is_over_whatever_it_is_called() {
    assert!(is_over("1234 (sh) Z 1 2 3"));
    assert!(is_over("1234 (a) S (b) Z 1 2 3"));
    assert!(!is_over("1234 (a) Z 1) S 1 2 3"));
    assert!(!is_over(&stat_line("sh", 77)));
    assert!(!is_over(""));
}

/// `comm` with spaces and parentheses parses correctly.
#[test]
fn a_comm_containing_spaces_and_parens_does_not_shift_the_fields() {
    assert_eq!(
        parse_stat_starttime(&stat_line("sh -c (weird) ((", 77)),
        Some(77),
        "anchoring on the LAST paren is what makes this parse",
    );
}

#[test]
fn a_truncated_or_malformed_stat_line_is_no_answer() {
    assert_eq!(parse_stat_starttime(""), None);
    assert_eq!(
        parse_stat_starttime("1234 (claude) S 1 2 3"),
        None,
        "too few fields to reach starttime",
    );
    assert_eq!(parse_stat_starttime("1234 claude S"), None, "no paren");
    let non_numeric = stat_line("claude", 5).replace(" 5 ", " notanumber ");
    assert_eq!(
        parse_stat_starttime(&non_numeric),
        None,
        "a field that is not a number is no answer, never a guess",
    );
}

#[test]
fn btime_is_read_from_its_own_line() {
    let proc_stat = "cpu  1 2 3\nintr 5\nbtime 1700000000\nprocesses 9\n";
    assert_eq!(parse_btime(proc_stat), Some(1_700_000_000));
    assert_eq!(parse_btime("cpu 1\n"), None, "no btime line");
    assert_eq!(parse_btime("btime soon\n"), None, "non-numeric");
}

#[test]
fn ticks_convert_to_unix_ms_and_refuse_a_zero_rate() {
    // 250 ticks at 100 Hz is 2.5 s after a boot at t = 1000 s.
    assert_eq!(ticks_since_boot_to_unix_ms(250, 1000, 100), Some(1_002_500));
    assert_eq!(ticks_since_boot_to_unix_ms(250, 1000, 0), None);
    assert_eq!(ticks_since_boot_to_unix_ms(u64::MAX, 1, 100), None);
}

#[test]
fn impossible_pids_are_no_answer() {
    for pid in [0, -1, i32::MAX] {
        assert_eq!(process_start_time(pid), None);
        assert_eq!(process_start_ms(pid), None);
        assert_eq!(process_parent(pid), None);
    }
}

/// This process reads its own start time, identically twice.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn process_start_ms_of_self_is_stable_and_nonzero() {
    let pid = i32::try_from(std::process::id()).expect("pid fits i32");
    let raw = process_start_time(pid).expect("our own start time is queryable");
    assert!(raw > 0, "a real start time, not a placeholder");
    assert_eq!(process_start_time(pid), Some(raw), "stable across calls");

    let first = process_start_ms(pid).expect("our own start ms is queryable");
    assert!(process_parent(pid).is_some(), "a live process has a parent");
    assert_eq!(process_start_ms(pid), Some(first), "stable across calls");
    let now_ms = u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_millis(),
    )
    .expect("ms fits u64");
    assert!(first > 1_577_836_800_000, "a Unix-ms value, got {first}");
    assert!(
        first <= now_ms + 1_000,
        "{first} is in the future of {now_ms}"
    );
}
