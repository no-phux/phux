//! `PHUX_LOG`: a server writes there too what it says.

use super::*;

#[test]
fn a_started_server_writes_to_the_log_that_phux_log_names() {
    let mut fixture = Fixture::new();
    let log = fixture.dir.path().join("own.log");
    let mut command = fixture.command();
    // The fixture turns logging off, which the server in Rust obeys.
    command
        .env("RUST_LOG", "phux=info")
        .env("PHUX_LOG", &log)
        .args(["server", "--ensure"]);
    assert_success(&bounded_output(&mut command));
    fixture.server.capture_pid();
    let has = || std::fs::read_to_string(&log).is_ok_and(|text| text.contains("server"));
    assert!(common::eventually(Duration::from_secs(2), has));
    fixture.assert_cleaned_up();
}
