//! What a run against a 2.0 server leaves of its connection.

use super::super::super::diagnostics::validate_trace_two;
use super::super::{error, trace};

#[test]
fn over_protocol_2_the_usable_attempt_was_answered_by_it() {
    let good = trace(true);
    let answered = |after: &str| {
        let row = good.lines().find(|row| row.contains(after)).unwrap();
        let two = row.replace(after, "answered_two");
        good.replace(row, &format!("{row}\n{two}"))
    };
    let two = |data: &str| validate_trace_two(data.as_bytes(), true);
    assert!(two(&answered("hello_received")).is_ok());
    assert!(error(two(&good)).contains("protocol 2 answered"));
    assert!(two("").is_err(), "the relaunch writes one too");
    let cut = answered("hello_received").replace("topology_applied", "topology_received");
    assert!(error(two(&cut)).contains("missing usable inventory"));
}
