//! SIGTERM, SIGHUP and SIGINT give the terminal back, whether the client has
//! handlers of its own yet or not.

use std::time::{Duration, Instant};

use crate::common;

const DEADLINE: Duration = Duration::from_secs(20);
const SIGNALS: [i32; 3] = [libc::SIGTERM, libc::SIGHUP, libc::SIGINT];
const ENTER: &[u8] = b"\x1b[?1049h";
const LEAVE: &[u8] = b"\x1b[?1049l";

fn server(name: &str) -> common::ServerGuard {
    common::ServerGuard::builder(name)
        .seed_command("exec /bin/sh")
        .start()
}

fn attach(server: &common::ServerGuard) -> common::PtyAttach {
    common::PtyAttach::start(&server.socket, &[], (100, 30), &[])
}

fn count(client: &common::PtyAttach, needle: &[u8]) -> usize {
    let written = client.transcript();
    written
        .windows(needle.len())
        .filter(|part| *part == needle)
        .count()
}

fn await_count(client: &common::PtyAttach, needle: &[u8], least: usize) {
    let deadline = Instant::now() + DEADLINE;
    while count(client, needle) < least {
        assert!(Instant::now() < deadline, "never wrote {needle:?}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_signal_right_after_the_entry_gives_the_terminal_back() {
    let server = server("early-signals");
    for signal in SIGNALS.into_iter().cycle().take(12) {
        let mut client = attach(&server);
        await_count(&client, ENTER, 1);
        client.signal(signal);
        client.wait_exit(DEADLINE);
        assert!(client.terminal_is_cooked(), "signal {signal}");
        await_count(&client, LEAVE, 1);
    }
}

#[test]
#[ignore = "spawns a real server and attached PTY client; run in the e2e lane"]
fn a_later_signal_ends_as_that_signal() {
    let server = server("late-signals");
    for signal in SIGNALS {
        let mut client = attach(&server);
        client.await_painted(&["+ session", "$ "], DEADLINE);
        client.signal(signal);
        // An exit of its own. A signal that ended it would give no such code.
        let status = client.wait_exit(DEADLINE);
        assert_eq!(
            status.exit_code(),
            128 + signal.unsigned_abs(),
            "{status:?}"
        );
        assert!(client.terminal_is_cooked());
        await_count(&client, LEAVE, 1);
        assert!(!client.painted().contains("failed"), "{}", client.painted());
    }
}
