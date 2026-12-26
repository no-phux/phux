//! A pane whose engine fails keeps its program and its input, says what happened, and comes back.
//! Only Blood's engine survives its own fault, and fails on request for this test.

use crate::common;

use std::time::Duration;

use common::ServerGuard;

/// Counts its size changes, echoes its input, and fails the engine on demand. The filler is what a
/// read of the history finds packed.
const PROGRAM: &str = r#"
n=0
trap 'n=$((n+1)); echo "size $n $(stty size)"' WINCH
i=0; while [ $i -lt 6000 ]; do echo "filler $i"; i=$((i+1)); done
echo "pid $$"
while :; do
  if read -r line; then
    case $line in
      fault*) printf '\033]7;%s\033\\' "$line"; echo armed ;;
      *) echo "got $line" ;;
    esac
  fi
done
"#;

fn screen(server: &ServerGuard) -> String {
    server.success(&["snapshot", "work"])
}

fn say(server: &ServerGuard, line: &str) {
    server.success(&["send-keys", "work", line, "Enter"]);
}

fn pid(screen: &str) -> Option<u32> {
    let pid = screen.lines().find_map(|line| line.strip_prefix("pid "))?;
    pid.trim().parse().ok()
}

#[allow(clippy::print_stderr, reason = "says that the test did nothing")]
fn fails_on_request() -> bool {
    let able = option_env!("GHOSTTY_DIR").is_some();
    if !able {
        eprintln!("skipped: libghostty does not fail on request");
    }
    able
}

/// A server whose pane runs [`PROGRAM`], up to its last line.
fn start(log: &std::path::Path) -> ServerGuard {
    let server = ServerGuard::builder("fault")
        .env("SHELL", "/bin/sh")
        .env("PHUX_TEST_ENGINE_FAULT", "1")
        .env("PHUX_LOG", log)
        .seed_command(PROGRAM)
        .start();
    server.success(&["wait", "--until", "pid ", "--timeout", "30", "work"]);
    server
}

/// Fail the engine at `fault` by `provoke`, and see the pane live on.
fn survives(fault: &str, provoke: impl Fn(&ServerGuard)) {
    if !fails_on_request() {
        return;
    }
    let log = tempfile::NamedTempFile::new().expect("log");
    let server = start(log.path());
    let wait = |what: &str| {
        let seen = common::eventually(Duration::from_secs(30), || screen(&server).contains(what));
        assert!(seen, "{fault}: no {what:?} in {}", screen(&server));
    };
    let before = screen(&server);
    say(&server, &format!("fault {fault}"));
    provoke(&server);
    wait("size 2 ");
    let after = screen(&server);
    assert!(after.contains("terminal engine failed"), "{fault}: {after}");
    say(&server, "hello");
    wait("got hello");
    let log = std::fs::read_to_string(log.path()).expect("read log");
    let named = log
        .lines()
        .any(|line| line.contains(&format!("{fault} ")) && line.contains("trap"));
    assert!(named, "{fault}: the log names the call: {log}");
    assert!(
        !log.contains("hello"),
        "{fault}: the log holds no text of the person's"
    );
    let child = pid(&before).expect("pid");
    assert!(
        common::process_exists(child),
        "{fault}: the program {child} runs"
    );
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_comes_back_from_a_fault_at_a_write() {
    survives("write", |server| say(server, "more"));
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_comes_back_from_a_fault_at_a_resize() {
    survives("resize", |server| {
        server.success(&["resize", "work", "100x30"]);
    });
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_pane_comes_back_from_a_fault_at_a_read_of_history() {
    survives("format", |server| {
        server.run(&["snapshot", "--scrollback", "0", "work"]);
    });
}

#[test]
#[ignore = "spawns a real phux server and an attached client; run via `just e2e`."]
fn an_attached_client_shows_the_failure_and_what_comes_after() {
    if !fails_on_request() {
        return;
    }
    let log = tempfile::NamedTempFile::new().expect("log");
    let server = start(log.path());
    let within = Duration::from_secs(30);
    let client = common::PtyAttach::start(&server.socket, &["work"], (120, 30), &[]);
    client.await_painted(&["pid "], within);
    say(&server, "fault write");
    say(&server, "more");
    client.await_painted(&["terminal engine failed"], within);
    say(&server, "hello");
    client.await_painted(&["got hello"], within);
}
